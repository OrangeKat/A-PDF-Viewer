//! The root view: document state, scrolling, zoom, tools, and key handling.
//!
//! Layout: titlebar (or standalone toolbar) on top; below it a row with the
//! scrollable page column and, when toggled, the notes pane. In fullscreen
//! the chrome is hidden so the page owns the monitor.
//!
//! All keybindings are declared in [`PdfViewer::init`] and scoped to
//! [`KEY_CONTEXT`], which the root element adopts in [`Render::render`].
//! Plain-letter bindings are scoped to the child [`PAGES_CONTEXT`] so they
//! stay out of the notes editor.

use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, rc::Rc};

use gpui::{
    App, AsyncApp, ClipboardItem, Context, CursorStyle, Entity, FocusHandle, Focusable, KeyBinding,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point,
    Rgba, Render, ScrollHandle, ScrollWheelEvent, WeakEntity, Window, WindowHandle, actions, div,
    point, prelude::*, px,
};

use crate::{
    annotations,
    highlight::HighlightRect,
    notes::NotesEditor,
    page::{self, PageBoundsMap, PagePaint},
    pdf::{
        document::{CharBox, PageInfo},
        Document,
    },
    presentation::{self, PresentationView},
    scrollbar,
    selection::{self, Selection},
    theme::{self, Theme},
    titlebar, toolbar, update,
};
#[cfg(windows)]
use crate::win32;

actions!(
    apv,
    [
        OpenFile,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        ScrollDown,
        ScrollUp,
        NextPage,
        PreviousPage,
        FirstPage,
        LastPage,
        ToggleHighlighter,
        Cancel,
        ToggleNotes,
        Present,
        SaveNotes,
        CheckForUpdates,
        Undo,
        Redo,
        CopySelection,
        SelectAll,
        ToggleFullscreen,
        ExportReview,
        Quit,
    ]
);

/// Key context adopted by the root element; modifier-key bindings are
/// scoped to it and remain active anywhere in the window (including the
/// notes editor, since it sits inside this element).
pub const KEY_CONTEXT: &str = "PdfViewer";

/// Key context of the page column. Plain-letter bindings live here - NOT on
/// the root - so they only fire when the pages (not the notes editor) have
/// focus. Binding precedence is by depth, so notes input wins in the editor.
pub const PAGES_CONTEXT: &str = "Pages";

/// Pages render `BASE_PAGE_WIDTH_PX * zoom` pixels wide.
///
/// TODO: a proper fit-to-width mode, driven by the actual viewport width
/// (`window.viewport_size()`) and recomputed on resize.
const BASE_PAGE_WIDTH_PX: f32 = 800.0;
/// Vertical gap between pages. Must match the `.gap_3()` on the page column.
/// Public because the presentation window reuses the same layout math.
pub const PAGE_GAP_PX: f32 = 12.0;
/// Fallback scroll step when the viewport height isn't known yet.
const MIN_SCROLL_STEP_PX: f32 = 120.0;
/// Highlights smaller than this fraction of the page are treated as
/// accidental clicks.
const MIN_HIGHLIGHT_AREA: f32 = 0.001;

/// Custom scrollbar geometry.
const SCROLLBAR_TRACK_WIDTH: f32 = 10.0;
const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const MIN_SCROLLBAR_THUMB_HEIGHT: f32 = 24.0;

/// Notes pane sizing. The pane is resizable by dragging its divider and can
/// be double-clicked to return to the default width.
const NOTES_DEFAULT_WIDTH_PX: f32 = 420.0;
const NOTES_MIN_WIDTH_PX: f32 = 260.0;
const NOTES_MAX_WIDTH_PX: f32 = 1_000.0;
/// Minimum width kept for the page column when the notes pane is wide.
const PAGES_MIN_WIDTH_PX: f32 = 360.0;

/// The system titlebar is replaced by a themed one on platforms where gpui
/// supports transparent titlebars; elsewhere the window manager draws it.
pub(crate) const CUSTOM_TITLEBAR: bool = cfg!(any(windows, target_os = "macos"));

const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 8.0;
const ZOOM_STEP: f32 = 1.25;
/// Scale applied per 120 logical pixels of Ctrl+wheel movement (about one
/// wheel notch).
const WHEEL_ZOOM_PER_NOTCH: f32 = 1.15;

/// Converts a Ctrl+wheel delta into a zoom multiplier. Positive deltas
/// (wheel up) zoom in; small trackpad deltas zoom gently.
fn wheel_zoom_factor(delta_px: f32) -> f32 {
    if delta_px == 0.0 {
        return 1.0;
    }
    let notches = (delta_px / 120.0).clamp(-3.0, 3.0);
    WHEEL_ZOOM_PER_NOTCH.powf(notches)
}

/// The active mouse tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// Drag over a page to select text; `Ctrl+C` copies it.
    Select,
    /// Drag over a page to lay down a highlight; right-click erases.
    Highlighter,
}

/// A highlight drag in progress.
#[derive(Clone, Copy)]
struct DragState {
    page: usize,
    start: (f32, f32),
    current: (f32, f32),
}

/// A scrollbar-thumb drag in progress.
#[derive(Clone, Copy)]
struct ScrollbarDrag {
    start_y: f32,
    start_scrolled: f32,
}

/// A notes-pane divider drag in progress.
#[derive(Clone, Copy)]
struct NotesResize {
    start_x: f32,
    start_width: f32,
}

/// One undoable highlight change: quads added and/or replaced.
#[derive(Clone)]
struct HighlightEdit {
    added: Vec<HighlightRect>,
    removed: Vec<HighlightRect>,
}

/// The root view. Owns everything the user interacts with.
pub struct PdfViewer {
    focus_handle: FocusHandle,
    /// Focus handle of the page column; plain-letter bindings hang off its
    /// `Pages` key context.
    pages_handle: FocusHandle,
    scroll: ScrollHandle,
    document: Option<Document>,
    zoom: f32,
    error: Option<String>,
    tool: Tool,
    highlight_color: Rgba,
    highlights: Vec<HighlightRect>,
    drag: Option<DragState>,
    /// Page bounds as laid out in the main window, recorded by the page
    /// overlay canvas each frame (see `page.rs`).
    page_bounds: PageBoundsMap,
    notes: Entity<NotesEditor>,
    notes_open: bool,
    presentation: Option<WindowHandle<PresentationView>>,
    /// Status line for the self-updater (shown in the toolbar).
    update_status: Option<String>,
    /// Newer version offered by the update channel, if one was found.
    update_available: Option<String>,
    /// Scrollbar thumb drag in progress.
    scrollbar_drag: Option<ScrollbarDrag>,
    /// Width of the notes pane, in logical pixels.
    notes_width: f32,
    /// Notes divider drag in progress.
    notes_resize: Option<NotesResize>,
    /// Sidecar for the open document's highlights (`<file>.apv.json`).
    annotations_path: Option<PathBuf>,
    /// False in demo mode or after a sidecar load failure, so an unreadable
    /// file is never silently overwritten.
    persist_annotations: bool,
    /// Short-lived status line for export/save feedback.
    status: Option<String>,
    /// Next annotation group id (quads from one drag share it).
    next_group: u32,
    /// Undo/redo stacks for highlight edits.
    history: Vec<HighlightEdit>,
    redo_stack: Vec<HighlightEdit>,
    /// Page under the pointer whose text the cursor is over (I-beam).
    hover_text_page: Option<usize>,
    /// Current text selection, in `Select` mode.
    selection: Option<Selection>,
}

impl PdfViewer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // The notes editor gets a weak handle back to the viewer once this
        // entity exists - see `wire_notes`.
        let notes = cx.new(|cx| NotesEditor::new(cx));
        Self {
            focus_handle: cx.focus_handle(),
            pages_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            document: None,
            zoom: 1.0,
            error: None,
            tool: Tool::Select,
            highlight_color: theme::highlight_colors()[0],
            highlights: Vec::new(),
            drag: None,
            page_bounds: Rc::new(RefCell::new(HashMap::new())),
            notes,
            notes_open: false,
            presentation: None,
            update_status: None,
            update_available: None,
            scrollbar_drag: None,
            notes_width: NOTES_DEFAULT_WIDTH_PX,
            notes_resize: None,
            annotations_path: None,
            persist_annotations: false,
            status: None,
            next_group: 1,
            history: Vec::new(),
            redo_stack: Vec::new(),
            hover_text_page: None,
            selection: None,
        }
    }

    /// Hands the notes editor a weak reference to its owning viewer
    /// (it can't exist during `new`). Called once after construction.
    pub fn wire_notes(&mut self, cx: &mut Context<Self>) {
        let viewer = cx.entity();
        self.notes
            .update(cx, |notes, _| notes.set_viewer(viewer.downgrade()));
    }

    /// Registers the default keybindings. Called once at startup.
    ///
    /// Plain-letter keys are scoped to the page column's context: when the
    /// notes editor has focus, deeper bindings and the platform's text-input
    /// path win, so typing "h" or space inserts text instead of triggering
    /// viewer actions.
    pub fn init(cx: &mut App) {
        use PAGES_CONTEXT as P;
        cx.bind_keys([
            // Window-wide (work from the notes editor too, via context ancestry).
            KeyBinding::new("ctrl-o", OpenFile, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-=", ZoomIn, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-shift-=", ZoomIn, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl--", ZoomOut, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-0", ResetZoom, Some(KEY_CONTEXT)),
            KeyBinding::new("escape", Cancel, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-n", ToggleNotes, Some(KEY_CONTEXT)),
            KeyBinding::new("f5", Present, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-s", SaveNotes, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-shift-u", CheckForUpdates, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-e", ExportReview, Some(KEY_CONTEXT)),
            KeyBinding::new("f11", ToggleFullscreen, Some(KEY_CONTEXT)),
            // Page column only: selection acts on the pages, so these stay
            // out of the notes editor's way.
            KeyBinding::new("down", ScrollDown, Some(P)),
            KeyBinding::new("up", ScrollUp, Some(P)),
            KeyBinding::new("j", ScrollDown, Some(P)),
            KeyBinding::new("k", ScrollUp, Some(P)),
            KeyBinding::new("h", ToggleHighlighter, Some(P)),
            KeyBinding::new("space", NextPage, Some(P)),
            KeyBinding::new("shift-space", PreviousPage, Some(P)),
            KeyBinding::new("pagedown", NextPage, Some(P)),
            KeyBinding::new("pageup", PreviousPage, Some(P)),
            KeyBinding::new("right", NextPage, Some(P)),
            KeyBinding::new("left", PreviousPage, Some(P)),
            KeyBinding::new("g", FirstPage, Some(P)),
            KeyBinding::new("home", FirstPage, Some(P)),
            KeyBinding::new("shift-g", LastPage, Some(P)),
            KeyBinding::new("end", LastPage, Some(P)),
            KeyBinding::new("ctrl-z", Undo, Some(P)),
            KeyBinding::new("ctrl-shift-z", Redo, Some(P)),
            KeyBinding::new("ctrl-y", Redo, Some(P)),
            KeyBinding::new("ctrl-c", CopySelection, Some(P)),
            KeyBinding::new("ctrl-a", SelectAll, Some(P)),
        ]);
        // Quit works from anywhere (no context), like a proper app action.
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("ctrl-q", Quit, None)]);
    }

    /// The page column's focus handle. Focusing this (rather than the root)
    /// keeps the plain-letter page bindings live.
    pub fn pages_focus_handle(&self, _cx: &App) -> FocusHandle {
        self.pages_handle.clone()
    }

    /// Seeds demo content (text highlights + notes + split pane). Used by
    /// the `--demo` startup flag.
    pub fn enable_demo(&mut self, cx: &mut Context<Self>) {
        // Demo content is illustrative only: never write it over the real
        // sidecar files.
        self.persist_annotations = false;
        self.highlights.clear();
        self.notes_open = true;
        self.notes.update(cx, |notes, cx| notes.load_demo(cx));
        if let Some(doc) = self.document.as_ref() {
            // Seed through the real commit path: first a text-snapped
            // highlight over the title line, then an overlapping one in
            // another color (which replaces the first), plus a free rect on
            // the next page. This also makes Ctrl+Z demonstrable.
            let colors = theme::highlight_colors();
            let drag = demo_text_drag(doc, 0);
            let yellow = drag
                .map(|(start, end)| drag_quads(doc, 0, start, end, colors[0], 1))
                .unwrap_or_default();
            let green = drag
                .map(|(start, end)| drag_quads(doc, 0, start, end, colors[1], 2))
                .unwrap_or_default();
            let free_rect = HighlightRect::new(1, 0.30, 0.50, 0.80, 0.62, colors[3]).with_group(3);

            if !yellow.is_empty() {
                self.commit_quads(0, yellow);
                if !green.is_empty() {
                    self.commit_quads(0, green);
                }
                self.commit_quads(1, vec![free_rect]);
                self.next_group = 4;
            }
        }
        cx.notify();
    }

    // -- Public state --------------------------------------------------------

    /// Opens `path` and swaps it in as the current document.
    pub fn load_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match Document::open(&path) {
            Ok(document) => self.set_document(document, cx),
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn set_document(&mut self, document: Document, cx: &mut Context<Self>) {
        // Notes and highlights live in sidecars next to the PDF:
        // `thing.pdf.notes.md` and `thing.pdf.apv.json`.
        let notes_path = notes_sidecar(document.path());
        let annotations_path = annotations::sidecar_path(document.path());
        self.notes
            .update(cx, |notes, cx| notes.set_file(notes_path, cx));

        self.status = None;
        match annotations::load(&annotations_path) {
            Ok(loaded) => {
                // Ignore annotations for pages this document does not have
                // (for example, a sidecar left over from another revision).
                let page_count = document.page_count();
                self.highlights = loaded
                    .into_iter()
                    .filter(|highlight| highlight.page < page_count)
                    .collect();
                self.persist_annotations = true;
            }
            Err(error) => {
                eprintln!("APV: {error:#}");
                self.highlights.clear();
                // Park the unreadable file instead of overwriting it, then
                // start a fresh sidecar so new work is still saved.
                let backup = annotations::backup_path(&annotations_path);
                if std::fs::rename(&annotations_path, &backup).is_ok() {
                    self.persist_annotations = true;
                    self.status = Some("unreadable highlights backed up".into());
                } else {
                    self.persist_annotations = false;
                    self.status = Some("could not read saved highlights".into());
                }
            }
        }
        self.next_group = self
            .highlights
            .iter()
            .map(|highlight| highlight.group)
            .max()
            .unwrap_or(0)
            .wrapping_add(1)
            .max(1);
        self.annotations_path = Some(annotations_path);
        self.selection = None;
        self.drag = None;
        self.document = Some(document);
        self.error = None;
        self.zoom = 1.0;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    // -- Read-only accessors for the presentation window ---------------------

    pub(crate) fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    /// The 0-based page currently at the top of the presenter's viewport.
    pub(crate) fn visible_page(&self) -> usize {
        self.document
            .as_ref()
            .map(|doc| Self::current_page(doc.pages(), self.scrolled_by(), self.page_width()))
            .unwrap_or(0)
    }

    /// Moves the presenter's viewport by `by` pages and notifies observers.
    pub(crate) fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        let page_width = self.page_width();
        let current = Self::current_page(doc.pages(), self.scrolled_by(), page_width);
        let target =
            (current as isize + by).clamp(0, doc.page_count() as isize - 1) as usize;
        let top = Self::page_top(doc.pages(), target, page_width);
        self.scroll.set_offset(point(px(0.), px(-top)));
        cx.notify();
    }

    /// Highlights for one page, filtered from the full list.
    pub(crate) fn highlights_for(highlights: &[HighlightRect], page: usize) -> Vec<HighlightRect> {
        highlights.iter().filter(|h| h.page == page).copied().collect()
    }

    /// The full highlight list, cloned. For views that need it alongside a
    /// mutable document borrow.
    pub(crate) fn all_highlights(&self) -> Vec<HighlightRect> {
        self.highlights.clone()
    }

    // -- Layout helpers -----------------------------------------------------

    fn page_width(&self) -> f32 {
        BASE_PAGE_WIDTH_PX * self.zoom
    }

    /// The 0-based page currently at the top of the viewport, given the
    /// scroll position (`scrolled` = content pixels scrolled from the top).
    fn current_page(pages: &[PageInfo], scrolled: f32, page_width: f32) -> usize {
        let mut top = 0.0;
        for (index, info) in pages.iter().enumerate() {
            let height = info.height_at_width(page_width);
            if scrolled < top + height {
                return index;
            }
            top += height + PAGE_GAP_PX;
        }
        pages.len().saturating_sub(1)
    }

    /// The content-space y offset of page `index`'s top edge.
    fn page_top(pages: &[PageInfo], index: usize, page_width: f32) -> f32 {
        let mut top = 0.0;
        for info in &pages[..index] {
            top += info.height_at_width(page_width) + PAGE_GAP_PX;
        }
        top
    }

    /// Pages worth rendering: those intersecting the viewport (in content
    /// space), padded by one page of context either side. Pages outside the
    /// range are laid out as cheaply-sized placeholders - see the render
    /// loop - so a 500-page document stays interactive.
    pub(crate) fn visible_page_range(
        pages: &[PageInfo],
        page_width: f32,
        scrolled: f32,
        viewport_height: f32,
    ) -> std::ops::Range<usize> {
        let count = pages.len();
        let mut first = count; // count == an empty range when there's nothing
        let mut top = 0.0;
        for (index, info) in pages.iter().enumerate() {
            let bottom = top + info.height_at_width(page_width);
            if bottom > scrolled {
                first = index;
                break;
            }
            top = bottom + PAGE_GAP_PX;
        }
        if first == count {
            return 0..0;
        }

        // Scan forward past the bottom of the viewport, plus one page of
        // context (for page-turn animations and partial overdraw).
        let limit = scrolled + viewport_height;
        let mut last = first;
        let mut top = top;
        let mut context_left = 1;
        for (index, info) in pages.iter().enumerate().skip(first) {
            if top > limit && context_left == 0 {
                break;
            }
            last = index;
            if top > limit {
                context_left -= 1;
            }
            top += info.height_at_width(page_width) + PAGE_GAP_PX;
        }

        // One page of context above as well.
        first = first.saturating_sub(1);
        first..(last + 1).min(count)
    }

    fn scrolled_by(&self) -> f32 {
        // gpui scroll offsets grow negative as you scroll down.
        -(self.scroll.offset().y.to_f64() as f32)
    }

    /// Maps a window-space position to page fractions (0..1), if it lands
    /// on page `index`.
    fn page_point(&self, index: usize, position: &Point<Pixels>) -> Option<(f32, f32)> {
        let bounds = self.page_bounds.borrow().get(&index).copied()?;
        let local = bounds.localize(position)?;
        let x = local.x / bounds.size.width;
        let y = local.y / bounds.size.height;
        Some((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
    }

    // -- Tool state ----------------------------------------------------------

    pub(crate) fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        // A selection belongs to Select mode; a highlight drag belongs to
        // Highlighter mode. Do not carry either across a tool change.
        self.selection = None;
        self.drag = None;
        cx.notify();
    }

    pub(crate) fn set_highlight_color(&mut self, color: Rgba, cx: &mut Context<Self>) {
        self.highlight_color = color;
        // Picking a color implies you want to highlight with it.
        if self.tool != Tool::Highlighter {
            self.tool = Tool::Highlighter;
        }
        cx.notify();
    }

    /// Shows or hides the notes pane, moving focus with it.
    pub(crate) fn toggle_notes_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notes_open = !self.notes_open;
        if self.notes_open {
            // Opening on a narrow window must not squeeze the pages away.
            let viewport = window.viewport_size().width.to_f64() as f32;
            self.notes_width = Self::clamp_notes_width(self.notes_width, viewport);
            if self.notes.read(cx).preview() {
                // Preview is read-only; keep page keys live.
                window.focus(&self.pages_handle);
            } else {
                // Start typing right away.
                window.focus(&self.notes.focus_handle(cx));
            }
        } else {
            window.focus(&self.pages_handle);
        }
        cx.notify();
    }

    /// Switches the notes pane between source editing and rendered preview.
    fn toggle_notes_preview(
        &mut self,
        _: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = self.notes.update(cx, |notes, cx| notes.toggle_preview(cx));
        if preview {
            window.focus(&self.pages_handle);
        } else {
            window.focus(&self.notes.focus_handle(cx));
        }
        cx.notify();
    }

    // -- Page mouse handling ---------------------------------------------------

    /// Mouse-down on a page: start a highlight drag or a text selection,
    /// depending on the active tool. Also moves keyboard focus to the page
    /// column so `Ctrl+C` and `Ctrl+A` act on the selection.
    pub(crate) fn page_mouse_down(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notes_resize.is_some() || self.scrollbar_drag.is_some() {
            return;
        }
        window.focus(&self.pages_handle);
        let Some(point) = self.page_point(index, &event.position) else {
            return;
        };

        match self.tool {
            Tool::Highlighter => {
                self.drag = Some(DragState {
                    page: index,
                    start: point,
                    current: point,
                });
            }
            Tool::Select => {
                // Start even when the press is not exactly on a glyph: the
                // endpoint can snap once the drag reaches text.
                self.selection = Some(Selection::new(index, point));
            }
        }
        cx.notify();
    }

    pub(crate) fn page_mouse_move(
        &mut self,
        index: usize,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notes_resize.is_some() || self.scrollbar_drag.is_some() {
            return;
        }
        // A selection grows only while the left button is held.
        if self.tool == Tool::Select && event.pressed_button == Some(MouseButton::Left) {
            if let Some(point) = self.page_point(index, &event.position) {
                if let Some(selection) = self.selection.as_mut() {
                    if selection.page == index {
                        selection.focus = point;
                        cx.notify();
                    }
                }
            }
        }

        // A highlight drag follows the pointer and suppresses hover updates.
        if self.tool == Tool::Highlighter && self.drag.is_some() {
            let Some((x, y)) = self
                .drag
                .as_ref()
                .map(|drag| drag.page)
                .and_then(|page| self.page_point(page, &event.position))
            else {
                return;
            };
            if let Some(drag) = self.drag.as_mut() {
                drag.current = (x, y);
            }
            cx.notify();
            return;
        }

        // Hover cursor: an I-beam over text in either tool; the highlighter
        // also uses a crosshair over non-text areas.
        let over_text = self
            .page_point(index, &event.position)
            .map(|point| {
                self.document.as_ref().is_some_and(|doc| {
                    selection::hits_text(&doc.page_char_boxes(index), point)
                })
            })
            .unwrap_or(false);
        let hover = over_text.then_some(index);
        if self.hover_text_page != hover {
            self.hover_text_page = hover;
            cx.notify();
        }
    }

    pub(crate) fn page_mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.notes_resize.is_some() || self.scrollbar_drag.is_some() {
            return;
        }
        if self.tool == Tool::Select {
            // A selection needs both a real drag and text under at least one
            // endpoint; a plain click clears it.
            let valid = self.selection.is_some_and(|selection| {
                selection::is_drag(selection.anchor, selection.focus)
                    && self.document.as_ref().is_some_and(|doc| {
                        selection
                            .glyph_range(&doc.page_char_boxes(selection.page))
                            .is_some()
                    })
            });
            if !valid {
                self.selection = None;
            }
            cx.notify();
            return;
        }

        let Some(drag) = self.drag.take() else {
            return;
        };
        let group = self.next_group;
        self.next_group = self.next_group.wrapping_add(1);
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        let quads = drag_quads(
            doc,
            drag.page,
            drag.start,
            drag.current,
            self.highlight_color,
            group,
        );
        if quads.is_empty() {
            return;
        }
        self.commit_quads(drag.page, quads);
        cx.notify();
    }

    /// Commits a drag's quads as one undoable annotation. Highlights replace
    /// what is underneath instead of stacking: existing quads that
    /// substantially overlap the new ones are dropped.
    fn commit_quads(&mut self, page: usize, quads: Vec<HighlightRect>) {
        let replaced = self.overlapping_quads(page, &quads);
        if !replaced.is_empty() {
            self.highlights.retain(|h| !replaced.contains(h));
        }
        self.highlights.extend(quads.iter().copied());
        self.record_edit(HighlightEdit {
            added: quads,
            removed: replaced,
        });
        self.save_annotations();
    }

    /// Writes the current highlights beside the PDF. Called after every
    /// committed highlight change; failures surface as a short status.
    fn save_annotations(&mut self) {
        if !self.persist_annotations {
            return;
        }
        let result = match (&self.annotations_path, self.document.as_ref()) {
            (Some(path), Some(document)) => {
                Some(annotations::save(path, document, &self.highlights))
            }
            _ => None,
        };
        if let Some(Err(error)) = result {
            eprintln!("APV: failed to save highlights: {error:#}");
            self.status = Some("could not save highlights".into());
        }
    }

    /// The current selection as per-line quads on `index`, ready to paint.
    fn selection_quads(&self, doc: &Document, index: usize) -> Vec<(f32, f32, f32, f32)> {
        let Some(selection) = self.selection.filter(|selection| selection.page == index) else {
            return Vec::new();
        };
        let glyphs = doc.page_char_boxes(index);
        let Some((from, to)) = selection.glyph_range(&glyphs) else {
            return Vec::new();
        };
        selection::line_quads(&glyphs, from, to, 0.002)
    }

    /// The selected text, reconstructed from the glyph layer.
    fn selected_text(&self) -> String {
        let Some(selection) = self.selection else {
            return String::new();
        };
        let Some(doc) = self.document.as_ref() else {
            return String::new();
        };
        let glyphs = doc.page_char_boxes(selection.page);
        let Some((from, to)) = selection.glyph_range(&glyphs) else {
            return String::new();
        };
        selection::selected_text(&glyphs, from, to)
    }

    /// Right-click near a highlight erases the topmost one on that page.
    pub(crate) fn page_right_click(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.page_point(index, &event.position) else {
            return;
        };
        let Some(position) = self
            .highlights
            .iter()
            .rposition(|h| h.page == index && h.contains(x, y, 0.01))
        else {
            return;
        };
        let group = self.highlights[position].group;
        // One drag = one annotation: erase all of its quads.
        let removed: Vec<HighlightRect> = if group != 0 {
            self.highlights
                .iter()
                .filter(|h| h.group == group)
                .copied()
                .collect()
        } else {
            vec![self.highlights[position]]
        };
        self.highlights.retain(|h| !removed.contains(h));
        self.record_edit(HighlightEdit {
            added: Vec::new(),
            removed,
        });
        self.save_annotations();
        cx.notify();
    }

    // -- Undo / redo -----------------------------------------------------------

    /// Quads that a new highlight meaningfully overlaps (so they are
    /// replaced, never stacked).
    fn overlapping_quads(&self, page: usize, new_quads: &[HighlightRect]) -> Vec<HighlightRect> {
        self.highlights
            .iter()
            .filter(|existing| {
                existing.page == page
                    && new_quads
                        .iter()
                        .any(|new_quad| quads_overlap_significantly(existing, new_quad))
            })
            .copied()
            .collect()
    }

    fn record_edit(&mut self, edit: HighlightEdit) {
        self.history.push(edit);
        self.redo_stack.clear();
    }

    /// Applies an edit forward: removes what it removed, adds what it added.
    fn apply_edit(&mut self, edit: &HighlightEdit) {
        if !edit.removed.is_empty() {
            self.highlights.retain(|h| !edit.removed.contains(h));
        }
        self.highlights.extend(edit.added.iter().copied());
    }

    fn undo(&mut self, _: &Undo, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.history.pop() else {
            return;
        };
        // Undo applies the opposite of the edit, and redo re-applies the
        // edit itself.
        let inverse = HighlightEdit {
            added: edit.removed.clone(),
            removed: edit.added.clone(),
        };
        self.apply_edit(&inverse);
        self.redo_stack.push(edit);
        self.save_annotations();
        cx.notify();
    }

    fn redo(&mut self, _: &Redo, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.redo_stack.pop() else {
            return;
        };
        self.apply_edit(&edit);
        self.history.push(edit);
        self.save_annotations();
        cx.notify();
    }

    /// Wheel over the pages: Ctrl+wheel (Cmd on macOS) zooms; a plain wheel
    /// is left to the scroll container. Any scroll the container applied is
    /// superseded by `set_zoom`, which re-anchors the viewport.
    fn on_pages_scrolled(
        &mut self,
        event: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.secondary() {
            let delta = event.delta.pixel_delta(px(40.)).y.to_f64() as f32;
            let factor = wheel_zoom_factor(delta);
            if factor != 1.0 {
                self.set_zoom(self.zoom * factor);
                cx.notify();
            }
            return;
        }
        // Presentation windows observe this to follow free scrolling.
        cx.notify();
    }

    // -- Scrollbar -----------------------------------------------------------

    /// The custom scrollbar (track + thumb), positioned from the scroll
    /// handle's state. `None` when the document fits without scrolling.
    fn scrollbar_thumb(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let max = self.scroll.max_offset().height.to_f64() as f32;
        let viewport = self.scroll.bounds().size.height.to_f64() as f32;
        let scrolled = (-self.scroll.offset().y).to_f64() as f32;
        let thumb = scrollbar::thumb(viewport, max, scrolled, MIN_SCROLLBAR_THUMB_HEIGHT)?;

        let overlay = div()
            .absolute()
            .right(px(1.))
            .top_0()
            .bottom_0()
            .w(px(SCROLLBAR_TRACK_WIDTH))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::scrollbar_drag_start))
            .on_mouse_move(cx.listener(Self::scrollbar_drag_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::scrollbar_drag_end))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::scrollbar_drag_end))
            .child(
                div()
                    .absolute()
                    .left(px((SCROLLBAR_TRACK_WIDTH - SCROLLBAR_THUMB_WIDTH) / 2.0))
                    .w(px(SCROLLBAR_THUMB_WIDTH))
                    .top(px(thumb.top))
                    .h(px(thumb.height))
                    .rounded_full()
                    .bg(theme::translucent(theme.text, 0.22))
                    .hover(|this| this.bg(theme::translucent(theme.text, 0.42))),
            );
        Some(overlay.into_any_element())
    }

    fn scrollbar_drag_start(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.scrollbar_drag = Some(ScrollbarDrag {
            start_y: event.position.y.to_f64() as f32,
            start_scrolled: (-self.scroll.offset().y).to_f64() as f32,
        });
    }

    fn scrollbar_drag_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.scrollbar_drag else {
            return;
        };
        let max = self.scroll.max_offset().height;
        let viewport = self.scroll.bounds().size.height;
        if max <= px(0.) || viewport <= px(0.) {
            return;
        }
        let content = (viewport + max).to_f64() as f32;
        let track = viewport.to_f64() as f32;
        let dy = event.position.y.to_f64() as f32 - drag.start_y;
        let scrolled =
            (drag.start_scrolled + dy / track * content).clamp(0.0, max.to_f64() as f32);
        self.scroll.set_offset(point(px(0.), px(-scrolled)));
        cx.notify();
    }

    fn scrollbar_drag_end(
        &mut self,
        _: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.scrollbar_drag = None;
    }

    // -- Notes pane resizing ---------------------------------------------------

    /// Clamps a notes width so the pane stays usable and the page column
    /// keeps at least `PAGES_MIN_WIDTH_PX` on narrower windows.
    fn clamp_notes_width(width: f32, viewport: f32) -> f32 {
        let max = (viewport - PAGES_MIN_WIDTH_PX)
            .clamp(NOTES_MIN_WIDTH_PX, NOTES_MAX_WIDTH_PX);
        width.clamp(NOTES_MIN_WIDTH_PX, max)
    }

    fn notes_resize_start(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = window.viewport_size().width.to_f64() as f32;
        if event.click_count >= 2 {
            self.notes_width = Self::clamp_notes_width(NOTES_DEFAULT_WIDTH_PX, viewport);
            self.notes_resize = None;
            cx.notify();
            return;
        }
        self.notes_width = Self::clamp_notes_width(self.notes_width, viewport);
        self.notes_resize = Some(NotesResize {
            start_x: event.position.x.to_f64() as f32,
            start_width: self.notes_width,
        });
        cx.notify();
    }

    fn notes_resize_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.notes_resize else {
            return;
        };
        let delta = event.position.x.to_f64() as f32 - drag.start_x;
        let viewport = window.viewport_size().width.to_f64() as f32;
        self.notes_width = Self::clamp_notes_width(drag.start_width - delta, viewport);
        cx.notify();
    }

    fn notes_resize_end(
        &mut self,
        _: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notes_resize.take().is_some() {
            cx.notify();
        }
    }

    // -- Custom titlebar (Windows/macOS) ---------------------------------------

    pub(crate) fn titlebar_drag(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.toggle_maximize(window);
        } else {
            #[cfg(windows)]
            win32::start_drag(window);
            #[cfg(not(windows))]
            window.start_window_move();
        }
    }

    /// Maximize the window, or restore it when it is already maximized.
    pub(crate) fn toggle_maximize(&mut self, window: &mut Window) {
        #[cfg(windows)]
        win32::toggle_maximize(window);
        #[cfg(not(windows))]
        window.zoom_window();
    }

    pub(crate) fn window_minimize(
        &mut self,
        _: &MouseUpEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        win32::minimize(window);
        #[cfg(not(windows))]
        window.minimize_window();
    }

    pub(crate) fn window_zoom(
        &mut self,
        _: &MouseUpEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.toggle_maximize(window);
    }

    pub(crate) fn window_close(
        &mut self,
        _: &MouseUpEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.remove_window();
    }

    // -- Actions -------------------------------------------------------------

    fn open_file(&mut self, _: &OpenFile, _window: &mut Window, cx: &mut Context<Self>) {
        // TODO: also accept dropped files; gpui ships a drag-and-drop example
        // worth copying once this skeleton grows a settings surface.
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open PDF".into()),
        });
        cx.spawn(async move |viewer: WeakEntity<Self>, cx: &mut AsyncApp| {
            // Ok if the dialog ran at all, Some if a file was picked.
            let Ok(Ok(Some(paths))) = receiver.await else { return };
            let Some(path) = paths.first() else { return };
            // TODO(loading): loading runs here, on the UI thread, before the
            // dialog's result is committed. Fine for local files; remote or
            // very large ones will want a background loader + progress UI.
            let result = Document::open(path);
            viewer
                .update(cx, |viewer, cx| {
                    match result {
                        Ok(document) => viewer.set_document(document, cx),
                        Err(error) => viewer.error = Some(error.to_string()),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn zoom_in(&mut self, _: &ZoomIn, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom * ZOOM_STEP);
        cx.notify();
    }

    fn zoom_out(&mut self, _: &ZoomOut, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom / ZOOM_STEP);
        cx.notify();
    }

    fn reset_zoom(&mut self, _: &ResetZoom, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(1.0);
        cx.notify();
    }

    /// Sets the zoom level, anchored to the page currently in view so the
    /// viewport doesn't teleport.
    fn set_zoom(&mut self, zoom: f32) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let old_width = BASE_PAGE_WIDTH_PX * self.zoom;
        let new_width = BASE_PAGE_WIDTH_PX * zoom;
        let scrolled = self.scrolled_by();

        if let Some(doc) = self.document.as_ref() {
            let current = Self::current_page(doc.pages(), scrolled, old_width);
            let info = doc.pages()[current];
            let old_top = Self::page_top(doc.pages(), current, old_width);
            let within_page =
                ((scrolled - old_top) / info.height_at_width(old_width)).clamp(0.0, 1.0);
            let new_top = Self::page_top(doc.pages(), current, new_width)
                + within_page * info.height_at_width(new_width);
            self.zoom = zoom;
            self.scroll.set_offset(point(px(0.), px(-new_top)));
        } else {
            self.zoom = zoom;
        }
    }

    fn scroll_down(&mut self, _: &ScrollDown, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(scroll_step(window));
        cx.notify();
    }

    fn scroll_up(&mut self, _: &ScrollUp, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(-scroll_step(window));
        cx.notify();
    }

    /// Scrolls `delta` content pixels down (negative scrolls up), clamped to
    /// the document.
    fn scroll_by(&mut self, delta: f32) {
        // max_offset is >= 0; the scroll offset lives in [-max, 0].
        let max = self.scroll.max_offset().height;
        let next = (self.scroll.offset().y - px(delta)).clamp(px(0.) - max, px(0.));
        self.scroll.set_offset(point(px(0.), next));
    }

    fn next_page(&mut self, _: &NextPage, _window: &mut Window, cx: &mut Context<Self>) {
        self.step_page(1, cx);
    }

    fn previous_page(&mut self, _: &PreviousPage, _window: &mut Window, cx: &mut Context<Self>) {
        self.step_page(-1, cx);
    }

    fn first_page(&mut self, _: &FirstPage, _window: &mut Window, cx: &mut Context<Self>) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn last_page(&mut self, _: &LastPage, _window: &mut Window, cx: &mut Context<Self>) {
        let max = self.scroll.max_offset().height;
        self.scroll.set_offset(point(px(0.), px(0.) - max));
        cx.notify();
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        // Esc leaves fullscreen first, then clears any in-progress drag or
        // selection and returns to Select mode.
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.drag = None;
        self.selection = None;
        self.tool = Tool::Select;
        cx.notify();
    }

    fn toggle_fullscreen(
        &mut self,
        _: &ToggleFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.toggle_fullscreen();
        cx.notify();
    }

    fn copy_selection(
        &mut self,
        _: &CopySelection,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Selects every glyph on the page currently in view.
    fn select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        let page = Self::current_page(doc.pages(), self.scrolled_by(), self.page_width());
        let glyphs = doc.page_char_boxes(page);
        let (Some(first), Some(last)) = (glyphs.first(), glyphs.last()) else {
            return;
        };
        let center = |glyph: &CharBox| ((glyph.x0 + glyph.x1) / 2.0, (glyph.y0 + glyph.y1) / 2.0);
        self.selection = Some(Selection {
            page,
            anchor: center(first),
            focus: center(last),
        });
        cx.notify();
    }

    fn toggle_highlighter(
        &mut self,
        _: &ToggleHighlighter,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tool = if self.tool == Tool::Highlighter {
            Tool::Select
        } else {
            Tool::Highlighter
        };
        self.set_tool(tool, cx);
    }

    fn toggle_notes(&mut self, _: &ToggleNotes, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_notes_pane(window, cx);
    }

    fn save_notes(&mut self, _: &SaveNotes, _window: &mut Window, cx: &mut Context<Self>) {
        self.notes.update(cx, |notes, cx| notes.save(cx));
    }

    fn present(&mut self, _: &Present, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_presentation(cx);
    }

    fn export_review_action(
        &mut self,
        _: &ExportReview,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_review(cx);
    }

    /// Writes a standalone markdown review of this PDF's notes and
    /// highlights. The user picks the destination; if the platform has no
    /// save dialog, the file goes next to the PDF.
    pub(crate) fn export_review(&mut self, cx: &mut Context<Self>) {
        // Make sure both sidecars are current before taking the snapshot.
        self.notes.update(cx, |notes, cx| notes.save(cx));
        self.save_annotations();

        let Some(document) = self.document.as_ref() else {
            self.status = Some("open a PDF first".into());
            cx.notify();
            return;
        };
        let notes = self.notes.read(cx).content().to_string();
        let annotations = annotations::collect_review(document, &self.highlights);
        let markdown = annotations::review_markdown(
            document.file_name(),
            document.page_count(),
            &notes,
            &annotations,
            update::current_version(),
        );
        let directory = document
            .path()
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let suggested = annotations::review_file_name(document.path());
        let fallback = annotations::default_review_path(document.path());

        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        self.status = Some("choose where to save the review…".into());
        cx.notify();

        cx.spawn(async move |viewer: WeakEntity<Self>, cx: &mut AsyncApp| {
            let target = match receiver.await {
                Ok(Ok(Some(path))) => path,
                // Cancelled: clear the "choose a destination" prompt.
                Ok(Ok(None)) => {
                    viewer
                        .update(cx, |viewer, cx| {
                            viewer.status = None;
                            cx.notify();
                        })
                        .ok();
                    return;
                }
                // No dialog available: still produce the review beside the PDF.
                _ => fallback,
            };
            let result = std::fs::write(&target, markdown);
            viewer
                .update(cx, |viewer, cx| {
                    viewer.status = Some(match result {
                        Ok(()) => format!(
                            "review saved: {}",
                            target
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("review.md")
                        ),
                        Err(error) => format!("export failed: {error}"),
                    });
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    /// Checks the update channel; if a newer build is published, downloads
    /// it, swaps it in, and restarts into it. `Ctrl+Shift+U`.
    fn check_for_updates(&mut self, _: &CheckForUpdates, _window: &mut Window, cx: &mut Context<Self>) {
        self.install_update(cx);
    }

    /// Installs whatever the channel offers (also driven by the update
    /// button that appears when a newer version is known).
    pub(crate) fn install_update(&mut self, cx: &mut Context<Self>) {
        let url = update::manifest_url();

        self.update_status = Some("checking for updates…".into());
        self.update_available = None;
        cx.notify();

        cx.spawn(async move |viewer: WeakEntity<Self>, cx: &mut AsyncApp| {
            // All of it is blocking (curl, hashing, file renames) - keep it
            // off the UI thread.
            let result = cx
                .background_executor()
                .spawn(async move { update::check_and_stage(&url) })
                .await;

            viewer
                .update(cx, |viewer, cx| {
                    match result {
                        Ok(Some(staged)) => {
                            let exe_path = staged.exe_path.clone();
                            let version = staged.version.clone();
                            if !staged.notes.is_empty() {
                                update::warn(&format!("[update] {}: {}", version, staged.notes));
                            }
                            viewer.update_status =
                                Some(format!("updated to {version}, restarting…"));
                            cx.notify();
                            // Give the frame a moment to paint the status,
                            // then relaunch into the new binary.
                            cx.spawn(async move |viewer: WeakEntity<Self>, cx: &mut AsyncApp| {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(1200))
                                    .await;
                                viewer
                                    .update(cx, |_, cx| update::restart(cx, &exe_path))
                                    .ok();
                            })
                            .detach();
                        }
                        Ok(None) => {
                            viewer.update_status = Some("up to date".into());
                        }
                        Err(error) => {
                            viewer.update_status = Some(format!("{error:#}"));
                        }
                    }
                })
                .ok();
        })
        .detach();
    }

    /// Silent startup check: if the channel offers a newer version, show the
    /// update button. Errors stay quiet (the manual action reports them).
    pub fn check_updates_silently(&mut self, cx: &mut Context<Self>) {
        let url = update::manifest_url();
        cx.spawn(async move |viewer: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move { update::check_only(&url) })
                .await;
            if let Ok(Some(version)) = result {
                viewer
                    .update(cx, |viewer, cx| {
                        viewer.update_available = Some(version);
                        cx.notify();
                    })
                    .ok();
            }
        })
        .detach();
    }

    /// Opens (or focuses) the presentation window.
    pub fn open_presentation(&mut self, cx: &mut Context<Self>) {
        // If a presentation window is already open, bring it to the front.
        if let Some(handle) = &self.presentation {
            if handle.update(cx, |_, _, cx| cx.activate(true)).is_ok() {
                return;
            }
            self.presentation = None;
        }

        let viewer = cx.entity();
        let options = presentation::window_options(cx);

        // Open outside this entity's update: gpui paints the new window's
        // first frame synchronously, and that frame *reads* this entity -
        // an entity can't be borrowed at all while it's being updated.
        // Deferred effects run once the current update completes.
        cx.defer(move |cx: &mut App| {
            let viewer_for_window = viewer.clone();
            let result = cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| PresentationView::new(viewer_for_window, cx));
                window.focus(&view.read(cx).focus_handle(cx));
                view
            });
            viewer
                .update(cx, |viewer, cx| {
                    match result {
                        Ok(handle) => viewer.presentation = Some(handle),
                        Err(error) => {
                            viewer.error =
                                Some(format!("failed to open presentation window: {error}"));
                        }
                    }
                    cx.notify();
                });
        });
    }
}

fn scroll_step(window: &Window) -> f32 {
    ((window.viewport_size().height.to_f64() as f32) / 3.0).max(MIN_SCROLL_STEP_PX)
}

/// Notes sidecar path for a PDF: `thing.pdf.notes.md` next to the file.
fn notes_sidecar(pdf: &Path) -> PathBuf {
    let mut name = pdf.file_name().unwrap_or_default().to_os_string();
    name.push(".notes.md");
    pdf.with_file_name(name)
}

/// Highlight quads for one drag: when the drag touches text, it snaps to
/// the glyphs between the endpoints (merged into one quad per line);
/// otherwise it falls back to a free rectangle, which also keeps scanned
/// image pages highlightable.
fn drag_quads(
    doc: &Document,
    index: usize,
    start: (f32, f32),
    current: (f32, f32),
    color: Rgba,
    group: u32,
) -> Vec<HighlightRect> {
    let glyphs = doc.page_char_boxes(index);
    if let Some((from, to)) =
        selection::glyph_range(&glyphs, start, current, selection::SNAP_RADIUS)
    {
        let lines = selection::line_quads(&glyphs, from, to, 0.004);
        if !lines.is_empty() {
            return lines
                .into_iter()
                .map(|(x0, y0, x1, y1)| {
                    HighlightRect::new(index, x0, y0, x1, y1, color).with_group(group)
                })
                .collect();
        }
    }

    let rect = HighlightRect::new(index, start.0, start.1, current.0, current.1, color)
        .with_group(group);
    if rect.area() >= MIN_HIGHLIGHT_AREA {
        vec![rect]
    } else {
        Vec::new()
    }
}

/// Whether two quads overlap enough that painting the second should replace
/// the first (small overlaps from marker padding do not count).
fn quads_overlap_significantly(a: &HighlightRect, b: &HighlightRect) -> bool {
    let overlap_x = a.x1.min(b.x1) - a.x0.max(b.x0);
    let overlap_y = a.y1.min(b.y1) - a.y0.max(b.y0);
    if overlap_x <= 0.0 || overlap_y <= 0.0 {
        return false;
    }
    let overlap_area = overlap_x * overlap_y;
    let smaller = a.area().min(b.area()).max(f32::EPSILON);
    overlap_area > smaller * 0.25
}

/// Drag endpoints across the most prominent (tallest) text line of a page,
/// used to seed a demo highlight on any document with a text layer.
fn demo_text_drag(doc: &Document, index: usize) -> Option<((f32, f32), (f32, f32))> {
    let glyphs = doc.page_char_boxes(index);
    let height = |glyph: &CharBox| glyph.y1 - glyph.y0;
    let title = glyphs.iter().max_by(|a, b| height(a).total_cmp(&height(b)))?;

    let line: Vec<&CharBox> = glyphs
        .iter()
        .filter(|glyph| {
            let overlap = glyph.y1.min(title.y1) - glyph.y0.max(title.y0);
            overlap > height(title) * 0.5
        })
        .collect();
    let first = line.iter().min_by(|a, b| a.x0.total_cmp(&b.x0))?;
    let last = line.iter().max_by(|a, b| a.x1.total_cmp(&b.x1))?;

    let center = |glyph: &CharBox| {
        (
            (glyph.x0 + glyph.x1) / 2.0,
            (glyph.y0 + glyph.y1) / 2.0,
        )
    };
    Some((center(first), center(last)))
}

impl Render for PdfViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let fullscreen = window.is_fullscreen();
        // The bar is dense; only show transient status text when there is
        // room for it next to the controls.
        let show_status = window.viewport_size().width.to_f64() > 900.0;

        // Snapshot what the toolbar needs up front (owned), so nothing below
        // has to fight the document borrow.
        let title = self
            .document
            .as_ref()
            .map(|doc| doc.file_name().to_string())
            .unwrap_or_else(|| "No document open".to_string());
        let page_indicator = self.document.as_ref().map(|doc| {
            (
                Self::current_page(doc.pages(), self.scrolled_by(), self.page_width()) + 1,
                doc.page_count(),
            )
        });
        let page_width = self.page_width();
        let highlighting = self.tool == Tool::Highlighter;

        let content = match self.document.as_ref() {
            Some(doc) => {
                let count = doc.page_count();
                let mut pages = div()
                    .id("pages")
                    .key_context(PAGES_CONTEXT)
                    .track_focus(&self.pages_handle)
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    // gpui doesn't paint scrollbars; this reserves no space
                    // for its (invisible) one - a custom thumb is drawn below.
                    .scrollbar_width(px(0.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .py_3()
                    .on_scroll_wheel(cx.listener(Self::on_pages_scrolled));
                let viewport_height = window.viewport_size().height.to_f64() as f32;
                let visible = Self::visible_page_range(
                    doc.pages(),
                    page_width,
                    self.scrolled_by(),
                    viewport_height,
                );
                // Only pages in the visible range rasterize; the rest are
                // placeholders with the exact same size, so layout, scroll
                // and page-index math are unchanged.
                for index in 0..count {
                    let in_window = visible.contains(&index);
                    let paint = if in_window {
                        let highlights = Self::highlights_for(&self.highlights, index);
                        let preview = self
                            .drag
                            .filter(|drag| drag.page == index)
                            .map(|drag| {
                                drag_quads(
                                    doc,
                                    index,
                                    drag.start,
                                    drag.current,
                                    self.highlight_color,
                                    0,
                                )
                            })
                            .unwrap_or_default();
                        let cursor = if self.hover_text_page == Some(index) {
                            // I-beam over text in both tools: selection is
                            // always available; the highlighter also snaps.
                            CursorStyle::IBeam
                        } else if highlighting {
                            CursorStyle::Crosshair
                        } else {
                            CursorStyle::Arrow
                        };
                        Some(PagePaint {
                            highlights,
                            selection: self.selection_quads(doc, index),
                            preview,
                            bounds_sink: Some(self.page_bounds.clone()),
                            cursor,
                        })
                    } else {
                        None
                    };
                    pages = pages.child(match paint {
                        Some(paint) => page::interactive_page(
                            doc, index, page_width, &paint, cx, &theme,
                        ),
                        None => page::placeholder(doc, index, page_width, &theme),
                    });
                }

                // The page pane: the scroll container plus the scrollbar
                // overlay drawn on top of it.
                let mut pane = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(pages);
                if let Some(thumb) = self.scrollbar_thumb(&theme, cx) {
                    pane = pane.child(thumb);
                }
                pane.into_any_element()
            }
            None => empty_state(&theme).into_any_element(),
        };

        // The body row: pages, a draggable divider, and the notes pane when
        // toggled. The divider keeps the notes pane width user-controlled.
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .child(content);
        if self.notes_open {
            let viewport = window.viewport_size().width.to_f64() as f32;
            let notes_width = Self::clamp_notes_width(self.notes_width, viewport);
            body = body
                .child(notes_divider(&theme, cx))
                .child(notes_pane(&theme, &self.notes, notes_width, cx));
        }
        // Listen for resize drags on the whole row, not just the 5 px
        // divider: a fast cursor can leave the handle between frames.
        body = body
            .on_mouse_move(cx.listener(Self::notes_resize_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::notes_resize_end))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::notes_resize_end));

        let mut root = div()
            .id("apv")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .text_sm()
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::reset_zoom))
            .on_action(cx.listener(Self::scroll_down))
            .on_action(cx.listener(Self::scroll_up))
            .on_action(cx.listener(Self::next_page))
            .on_action(cx.listener(Self::previous_page))
            .on_action(cx.listener(Self::first_page))
            .on_action(cx.listener(Self::last_page))
            .on_action(cx.listener(Self::toggle_highlighter))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::toggle_notes))
            .on_action(cx.listener(Self::save_notes))
            .on_action(cx.listener(Self::present))
            .on_action(cx.listener(Self::check_for_updates))
            .on_action(cx.listener(Self::copy_selection))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::toggle_fullscreen))
            .on_action(cx.listener(Self::export_review_action))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo));

        // True fullscreen gives the page the whole monitor: no titlebar, no
        // toolbar. F11 or Esc brings the chrome back.
        if !fullscreen {
            let toolbar_state = toolbar::ToolbarState {
                title: &title,
                page: page_indicator,
                zoom: self.zoom,
                error: self.error.as_deref(),
                tool: self.tool,
                highlight_color: self.highlight_color,
                notes_open: self.notes_open,
                version: update::current_version(),
                update_status: self.update_status.as_deref(),
                update_available: self.update_available.as_deref(),
                status: if show_status {
                    self.status.as_deref()
                } else {
                    None
                },
            };
            root = root.child(if CUSTOM_TITLEBAR {
                // One seamless bar: title, every tool, window buttons.
                titlebar::render(&theme, &toolbar_state, cx)
            } else {
                toolbar::render(&theme, &toolbar_state, cx).into_any_element()
            });
        }
        root.child(body)
    }
}

impl Focusable for PdfViewer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The draggable separator between the page column and the notes pane.
///
/// Double-clicking it resets the pane to its default width.
fn notes_divider(theme: &Theme, cx: &mut Context<PdfViewer>) -> gpui::AnyElement {
    let hover = theme::translucent(theme.accent, 0.7);
    div()
        .flex_none()
        .w(px(5.))
        .h_full()
        .cursor(CursorStyle::ResizeLeftRight)
        .bg(theme::translucent(theme.border, 0.7))
        .hover(move |this| this.bg(hover))
        .on_mouse_down(MouseButton::Left, cx.listener(PdfViewer::notes_resize_start))
        .into_any_element()
}

/// The markdown notes pane at the requested width.
fn notes_pane(
    theme: &Theme,
    notes: &Entity<NotesEditor>,
    width: f32,
    cx: &mut Context<PdfViewer>,
) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(width))
        .flex()
        .flex_col()
        .border_l_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .flex_none()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_color(theme.text).child("Notes"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(notes_preview_toggle(theme, notes, cx))
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .child("autosaves"),
                        ),
                ),
        )
        .child(div().flex_1().min_h_0().child(notes.clone()))
}

/// The Preview/Edit switch in the notes header.
fn notes_preview_toggle(
    theme: &Theme,
    notes: &Entity<NotesEditor>,
    cx: &mut Context<PdfViewer>,
) -> gpui::AnyElement {
    let preview = notes.read(cx).preview();
    div()
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_color(theme.accent)
        .hover(|this| this.bg(theme.element_hover).cursor_pointer())
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(PdfViewer::toggle_notes_preview),
        )
        .child(if preview { "Edit" } else { "Preview" })
        .into_any_element()
}

/// What you see when no document is open.
fn empty_state(theme: &Theme) -> impl IntoElement {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            div()
                .text_xl()
                .text_color(theme.text)
                .child("No document open"),
        )
        .child(
            div()
                .text_color(theme.text_muted)
                .child("Press Ctrl+O, or pass a file path as an argument"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(height_pt: f32) -> PageInfo {
        PageInfo {
            width_pt: 100.0,
            height_pt,
        }
    }

    #[test]
    fn current_page_follows_the_scroll_offset() {
        // Three square pages, page width 100 -> each page is 100px tall.
        let pages = vec![page(100.0); 3];
        let width = 100.0;

        assert_eq!(PdfViewer::current_page(&pages, 0.0, width), 0);
        assert_eq!(PdfViewer::current_page(&pages, 50.0, width), 0);
        // Page 1 starts after 100px + a 12px gap.
        assert_eq!(PdfViewer::current_page(&pages, 112.0, width), 1);
        assert_eq!(PdfViewer::current_page(&pages, 224.0, width), 2);
        // Past the end clamps to the last page.
        assert_eq!(PdfViewer::current_page(&pages, 10_000.0, width), 2);
    }

    #[test]
    fn current_page_handles_an_empty_document() {
        assert_eq!(PdfViewer::current_page(&[], 0.0, 100.0), 0);
    }

    #[test]
    fn page_top_accumulates_heights_and_gaps() {
        let pages = vec![page(100.0); 3];
        assert_eq!(PdfViewer::page_top(&pages, 0, 100.0), 0.0);
        assert_eq!(PdfViewer::page_top(&pages, 1, 100.0), 112.0);
        assert_eq!(PdfViewer::page_top(&pages, 2, 100.0), 224.0);
    }

    #[test]
    fn visible_range_keeps_one_page_of_context() {
        let pages = vec![page(100.0); 10];
        let range = PdfViewer::visible_page_range(&pages, 100.0, 0.0, 100.0);
        assert_eq!(range, 0..2, "first page plus one page below");

        let deep = PdfViewer::visible_page_range(&pages, 100.0, 5.0 * 112.0 + 10.0, 100.0);
        assert!(deep.start <= 5, "includes a page above the viewport");
        assert!(deep.end > 5, "includes the page in the viewport");
    }

    #[test]
    fn visible_range_is_empty_without_pages() {
        assert_eq!(PdfViewer::visible_page_range(&[], 100.0, 0.0, 100.0), 0..0);
    }

    #[test]
    fn significant_overlap_replaces_but_marker_bleed_does_not() {
        let color = theme::highlight_colors()[0];
        let base = HighlightRect::new(0, 0.10, 0.10, 0.40, 0.14, color);
        // A thin edge touch from marker bleed: keep both.
        let bleed = HighlightRect::new(0, 0.398, 0.10, 0.60, 0.14, color);
        assert!(!quads_overlap_significantly(&base, &bleed));
        // A real overlap: replace.
        let overlap = HighlightRect::new(0, 0.12, 0.10, 0.50, 0.14, color);
        assert!(quads_overlap_significantly(&base, &overlap));
        // Disjoint: keep both.
        let disjoint = HighlightRect::new(0, 0.60, 0.60, 0.80, 0.64, color);
        assert!(!quads_overlap_significantly(&base, &disjoint));
    }

    #[test]
    fn ctrl_wheel_zoom_is_proportional_and_directional() {
        assert_eq!(wheel_zoom_factor(0.0), 1.0);
        assert!((wheel_zoom_factor(120.0) - WHEEL_ZOOM_PER_NOTCH).abs() < 1e-6);
        assert!(wheel_zoom_factor(-120.0) < 1.0);
        assert!(
            (wheel_zoom_factor(120.0) * wheel_zoom_factor(-120.0) - 1.0).abs() < 1e-6,
            "opposite directions are reciprocal"
        );
        assert_eq!(
            wheel_zoom_factor(10_000.0),
            wheel_zoom_factor(360.0),
            "very fast wheels are clamped to three notches"
        );
    }

    #[test]
    fn notes_width_is_clamped_to_usable_bounds() {
        // Wide window: normal values pass through, extremes clamp.
        assert_eq!(PdfViewer::clamp_notes_width(500.0, 2_000.0), 500.0);
        assert_eq!(PdfViewer::clamp_notes_width(10.0, 2_000.0), NOTES_MIN_WIDTH_PX);
        assert_eq!(PdfViewer::clamp_notes_width(5_000.0, 2_000.0), NOTES_MAX_WIDTH_PX);
        // Narrow window: the page column keeps its minimum, so the notes
        // pane stops shrinking at its own minimum.
        assert_eq!(PdfViewer::clamp_notes_width(500.0, 500.0), NOTES_MIN_WIDTH_PX);
    }

    #[test]
    fn notes_sidecar_lives_next_to_the_pdf() {
        let path = notes_sidecar(Path::new("/tmp/book.pdf"));
        assert_eq!(path, PathBuf::from("/tmp/book.pdf.notes.md"));
    }
}
