//! The root view: document state, scrolling, zoom, tools, and key handling.
//!
//! Layout: toolbar on top; below it a row with the scrollable page column
//! and (when toggled) the notes pane.
//!
//! All keybindings are declared in [`PdfViewer::init`] and scoped to
//! [`KEY_CONTEXT`], which the root element adopts in [`Render::render`].

use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, rc::Rc};

use gpui::{
    App, AsyncApp, Context, Entity, FocusHandle, Focusable, KeyBinding, MouseDownEvent,
    MouseMoveEvent, PathPromptOptions, Pixels, Point, Rgba, Render, ScrollHandle,
    ScrollWheelEvent, WeakEntity, Window, WindowHandle, actions, div, point, prelude::*, px,
};

use crate::{
    highlight::HighlightRect,
    notes::NotesEditor,
    page::{self, PageBoundsMap, PagePaint},
    pdf::{document::PageInfo, Document},
    presentation::{self, PresentationView},
    theme::{self, Theme},
    toolbar, update,
};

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
        Quit,
    ]
);

/// Key context adopted by the root element; modifier-key bindings are
/// scoped to it and remain active anywhere in the window (including the
/// notes editor, since it sits inside this element).
pub const KEY_CONTEXT: &str = "PdfViewer";

/// Key context of the page column. Plain-letter bindings live here — NOT on
/// the root — so they only fire when the pages (not the notes editor) have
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

const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 8.0;
const ZOOM_STEP: f32 = 1.25;

/// The active mouse tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// Pages ignore the mouse.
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
    /// Set by the `--demo` flag: seeds sample content for screenshots.
    demo: bool,
    /// Status line for the self-updater (shown in the toolbar).
    update_status: Option<String>,
}

impl PdfViewer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // The notes editor gets a weak handle back to the viewer once this
        // entity exists — see `wire_notes`.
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
            demo: false,
            update_status: None,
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
            // Page column only.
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

    /// Seeds demo content (highlights + notes + split pane). Used by the
    /// `--demo` startup flag.
    pub fn enable_demo(&mut self, cx: &mut Context<Self>) {
        self.demo = true;
        self.notes_open = true;
        self.notes.update(cx, |notes, cx| notes.load_demo(cx));
        if self.document.is_some() {
            self.highlights = demo_highlights();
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
        // Notes live in a sidecar next to the PDF: `thing.pdf.notes.md`.
        let notes_path = notes_sidecar(document.path());
        self.notes
            .update(cx, |notes, cx| notes.set_file(notes_path, cx));
        if self.demo {
            self.highlights = demo_highlights();
        } else {
            self.highlights.clear();
        }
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
            .map(|doc| Self::current_page(doc, self.scrolled_by(), self.page_width()))
            .unwrap_or(0)
    }

    /// Moves the presenter's viewport by `by` pages and notifies observers.
    pub(crate) fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        let page_width = self.page_width();
        let current = Self::current_page(doc, self.scrolled_by(), page_width);
        let target =
            (current as isize + by).clamp(0, doc.page_count() as isize - 1) as usize;
        let top = Self::page_top(doc, target, page_width);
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
    fn current_page(doc: &Document, scrolled: f32, page_width: f32) -> usize {
        let mut top = 0.0;
        for (index, info) in doc.pages().iter().enumerate() {
            let height = info.height_at_width(page_width);
            if scrolled < top + height {
                return index;
            }
            top += height + PAGE_GAP_PX;
        }
        doc.page_count().saturating_sub(1)
    }

    /// The content-space y offset of page `index`'s top edge.
    fn page_top(doc: &Document, index: usize, page_width: f32) -> f32 {
        let mut top = 0.0;
        for info in &doc.pages()[..index] {
            top += info.height_at_width(page_width) + PAGE_GAP_PX;
        }
        top
    }

    /// Pages worth rendering: those intersecting the viewport (in content
    /// space), padded by one page of context either side. Pages outside the
    /// range are laid out as cheaply-sized placeholders — see the render
    /// loop — so a 500-page document stays interactive.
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
            // Start typing right away.
            window.focus(&self.notes.focus_handle(cx));
        } else {
            window.focus(&self.pages_handle);
        }
        cx.notify();
    }

    // -- Page mouse handling ---------------------------------------------------

    /// Highlight drawing starts. Called from the page element's listener.
    pub(crate) fn page_mouse_down(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tool != Tool::Highlighter {
            return;
        }
        let Some((x, y)) = self.page_point(index, &event.position) else {
            return;
        };
        self.drag = Some(DragState {
            page: index,
            start: (x, y),
            current: (x, y),
        });
        cx.notify();
    }

    pub(crate) fn page_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.drag.as_ref().map(|drag| drag.page) else {
            return;
        };
        let Some((x, y)) = self.page_point(page, &event.position) else {
            return;
        };
        if let Some(drag) = self.drag.as_mut() {
            drag.current = (x, y);
        }
        cx.notify();
    }

    pub(crate) fn page_mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let highlight = HighlightRect::new(
            drag.page,
            drag.start.0,
            drag.start.1,
            drag.current.0,
            drag.current.1,
            self.highlight_color,
        );
        if highlight.area() >= MIN_HIGHLIGHT_AREA {
            // TODO: undo stack (ctrl-z) and persistence alongside the
            // notes sidecar; see the README roadmap.
            self.highlights.push(highlight);
        }
        cx.notify();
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
        if let Some(position) = self
            .highlights
            .iter()
            .rposition(|h| h.page == index && h.contains(x, y, 0.01))
        {
            self.highlights.remove(position);
            cx.notify();
        }
    }

    /// Passive wheel observer: lets the presentation window follow the
    /// presenter's free scrolling.
    fn on_pages_scrolled(
        &mut self,
        _: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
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
            let current = Self::current_page(doc, scrolled, old_width);
            let info = doc.pages()[current];
            let old_top = Self::page_top(doc, current, old_width);
            let within_page =
                ((scrolled - old_top) / info.height_at_width(old_width)).clamp(0.0, 1.0);
            let new_top = Self::page_top(doc, current, new_width)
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

    fn cancel(&mut self, _: &Cancel, _window: &mut Window, cx: &mut Context<Self>) {
        // Esc: drop whatever drag is in progress and fall back to select.
        self.drag = None;
        self.tool = Tool::Select;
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

    /// Checks the update channel; if a newer build is published, downloads
    /// it, swaps it in, and restarts into it. `Ctrl+Shift+U`.
    fn check_for_updates(&mut self, _: &CheckForUpdates, _window: &mut Window, cx: &mut Context<Self>) {
        let url = update::manifest_url();

        self.update_status = Some("checking for updates…".into());
        cx.notify();

        cx.spawn(async move |viewer: WeakEntity<Self>, cx: &mut AsyncApp| {
            // All of it is blocking (curl, hashing, file renames) — keep it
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
                                Some(format!("updated to {version} — restarting…"));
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
        // first frame synchronously, and that frame *reads* this entity —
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

/// Sample highlights for the `--demo` flag.
fn demo_highlights() -> Vec<HighlightRect> {
    let colors = theme::highlight_colors();
    vec![
        HighlightRect::new(0, 0.08, 0.06, 0.92, 0.17, colors[0]),
        HighlightRect::new(0, 0.08, 0.22, 0.55, 0.30, colors[1]),
        HighlightRect::new(1, 0.30, 0.50, 0.80, 0.62, colors[3]),
    ]
}

impl Render for PdfViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();

        // Snapshot what the toolbar needs up front (owned), so nothing below
        // has to fight the document borrow.
        let title = self
            .document
            .as_ref()
            .map(|doc| doc.file_name().to_string())
            .unwrap_or_else(|| "No document open".to_string());
        let page_indicator = self.document.as_ref().map(|doc| {
            (
                Self::current_page(doc, self.scrolled_by(), self.page_width()) + 1,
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
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .py_3()
                    .on_scroll_wheel(cx.listener(Self::on_pages_scrolled));
                let viewport_height = _window.viewport_size().height.to_f64() as f32;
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
                        let preview = self.drag.filter(|drag| drag.page == index).map(|drag| {
                            HighlightRect::new(
                                index,
                                drag.start.0,
                                drag.start.1,
                                drag.current.0,
                                drag.current.1,
                                self.highlight_color,
                            )
                        });
                        Some(PagePaint {
                            highlights,
                            preview,
                            bounds_sink: Some(self.page_bounds.clone()),
                            highlighting,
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
                pages.into_any_element()
            }
            None => empty_state(&theme).into_any_element(),
        };

        // The body row: pages, plus the notes pane when toggled.
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .child(content);
        if self.notes_open {
            body = body.child(notes_pane(&theme, &self.notes));
        }

        div()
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
            .child(toolbar::render(
                &theme,
                &toolbar::ToolbarState {
                    title: &title,
                    page: page_indicator,
                    zoom: self.zoom,
                    error: self.error.as_deref(),
                    tool: self.tool,
                    highlight_color: self.highlight_color,
                    notes_open: self.notes_open,
                    version: update::current_version(),
                    update_status: self.update_status.as_deref(),
                },
                cx,
            ))
            .child(body)
    }
}

impl Focusable for PdfViewer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The markdown notes pane.
fn notes_pane(theme: &Theme, notes: &Entity<NotesEditor>) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(420.))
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
                        .text_color(theme.text_muted)
                        .child("markdown · autosaves"),
                ),
        )
        .child(div().flex_1().min_h_0().child(notes.clone()))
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
