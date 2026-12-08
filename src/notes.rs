//! The markdown notes editor.
//!
//! A compact multi-line text editor built directly on gpui primitives
//! (modeled on the framework's `input` example): one custom element shapes
//! each line with markdown styling, and an [`EntityInputHandler`] wires
//! typed characters from the platform into the buffer.
//!
//! The buffer is displayed byte-for-byte - markdown markers are faded rather
//! than hidden - so cursor arithmetic stays exact. Notes autosave to a
//! sidecar file (see `set_file`).

use std::{ops::Range, path::PathBuf, time::Duration};

use unicode_segmentation::UnicodeSegmentation;

use gpui::{
    AnyElement, App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, Focusable, Font, FontStyle, FontWeight, GlobalElementId, IntoElement,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    Pixels, Point, Render, ScrollHandle, SharedString, ShapedLine, Style, StyledText, TextRun,
    UTF16Selection, WeakEntity, Window, actions, div, fill, point, prelude::*, px, relative,
    size,
};

use crate::{markdown, theme, theme::Theme, viewer::PdfViewer};

actions!(
    notes,
    [
        InsertNewline,
        Indent,
        Backspace,
        Delete,
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        LineStart,
        LineEnd,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Save,
        BlurToViewer,
    ]
);

pub const KEY_CONTEXT: &str = "NotesEditor";

/// Debounce window for autosaving after an edit.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(700);

/// The notes buffer and everything the editor needs to render and edit it.
pub struct NotesEditor {
    /// Weak handle back to the owning viewer, wired up after construction
    /// (see `PdfViewer::wire_notes`). Used for Esc-to-viewer and saving.
    viewer: Option<WeakEntity<PdfViewer>>,
    focus_handle: gpui::FocusHandle,
    scroll: ScrollHandle,
    content: String,
    selection: Range<usize>,
    selection_reversed: bool,
    is_selecting: bool,
    file: Option<PathBuf>,
    autosave: Option<gpui::Task<()>>,
    /// Show the rendered markdown instead of the source editor.
    preview: bool,
    // Layout stashed by the element's last paint, used for mouse mapping.
    last_lines: Vec<Option<ShapedLine>>,
    last_line_heights: Vec<Pixels>,
    last_bounds: Option<Bounds<Pixels>>,
}

impl NotesEditor {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            viewer: None,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            content: String::new(),
            selection: 0..0,
            selection_reversed: false,
            is_selecting: false,
            file: None,
            autosave: None,
            preview: false,
            last_lines: Vec::new(),
            last_line_heights: Vec::new(),
            last_bounds: None,
        }
    }

    /// Gives the editor its weak handle back to the owning viewer.
    pub fn set_viewer(&mut self, viewer: WeakEntity<PdfViewer>) {
        self.viewer = Some(viewer);
    }

    /// Registers the editor's keybindings (scoped to its own key context).
    pub fn init(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("enter", InsertNewline, Some(KEY_CONTEXT)),
            KeyBinding::new("tab", Indent, Some(KEY_CONTEXT)),
            KeyBinding::new("backspace", Backspace, Some(KEY_CONTEXT)),
            KeyBinding::new("delete", Delete, Some(KEY_CONTEXT)),
            KeyBinding::new("left", MoveLeft, Some(KEY_CONTEXT)),
            KeyBinding::new("right", MoveRight, Some(KEY_CONTEXT)),
            KeyBinding::new("up", MoveUp, Some(KEY_CONTEXT)),
            KeyBinding::new("down", MoveDown, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-left", SelectLeft, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-right", SelectRight, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-up", SelectUp, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-down", SelectDown, Some(KEY_CONTEXT)),
            KeyBinding::new("home", LineStart, Some(KEY_CONTEXT)),
            KeyBinding::new("end", LineEnd, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-a", SelectAll, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-c", Copy, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-x", Cut, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-v", Paste, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-s", Save, Some(KEY_CONTEXT)),
            KeyBinding::new("escape", BlurToViewer, Some(KEY_CONTEXT)),
        ]);
    }

    // -- File handling -------------------------------------------------------

    /// Points the editor at its sidecar file, loading existing notes.
    pub fn set_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.content = std::fs::read_to_string(&path).unwrap_or_default();
        self.selection = 0..0;
        self.selection_reversed = false;
        self.file = Some(path);
        cx.notify();
    }

    /// The current notes source. Used by the review export.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// True when the pane shows the rendered markdown preview.
    pub fn preview(&self) -> bool {
        self.preview
    }

    /// Switches between source editing and rendered preview. Returns the new
    /// state so the caller can move focus appropriately.
    pub fn toggle_preview(&mut self, cx: &mut Context<Self>) -> bool {
        self.preview = !self.preview;
        self.is_selecting = false;
        // The two modes have different content heights; start at the top.
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
        self.preview
    }

    /// Writes the buffer to the sidecar file, if one is set.
    pub fn save(&mut self, _cx: &mut Context<Self>) {
        if let Some(path) = &self.file {
            let _ = std::fs::write(path, &self.content);
        }
    }

    /// (Re)schedules the debounced autosave.
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.autosave = Some(cx.spawn(async move |editor: WeakEntity<Self>, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            editor.update(cx, |editor, cx| editor.save(cx)).ok();
        }));
    }

    /// Seeds a demo buffer. Used by the `--demo` startup flag.
    pub fn load_demo(&mut self, cx: &mut Context<Self>) {
        self.content = "# Reading notes\n\n\
                        The **split view** keeps these beside the PDF.\n\n\
                        - `Ctrl+N` toggles this pane\n\
                        - Drag over the page to *highlight*\n\
                        - `F5` shares the presentation window\n\n\
                        > Tip: notes autosave to a sidecar file.\n\n\
                        ```\nnotes live in <file>.notes.md\n```\n"
            .to_string();
        self.selection = 0..0;
        cx.notify();
    }

    // -- Buffer geometry -----------------------------------------------------

    fn lines(&self) -> Vec<&str> {
        // Split, don't use `.lines()`: a trailing newline must produce a
        // final empty line for the cursor to rest on.
        self.content.split('\n').collect()
    }

    fn line_count(&self) -> usize {
        self.lines().len()
    }

    fn line_start(&self, line: usize) -> usize {
        self.lines()[..line]
            .iter()
            .map(|l| l.len() + 1)
            .sum::<usize>()
    }

    fn line_col(&self, offset: usize) -> (usize, usize) {
        let lines = self.lines();
        let mut start = 0;
        for (ix, line) in lines.iter().enumerate() {
            let end = start + line.len();
            if offset <= end {
                return (ix, offset - start);
            }
            start = end + 1;
        }
        (lines.len().saturating_sub(1), 0)
    }

    // -- Cursor & selection --------------------------------------------------

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selection = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.end < self.selection.start {
            self.selection_reversed = !self.selection_reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        cx.notify();
    }

    /// Replaces `range` with `new_text`, placing the cursor after it.
    fn replace_range(&mut self, range: Range<usize>, new_text: &str, cx: &mut Context<Self>) {
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..]
        );
        let cursor = range.start + new_text.len();
        self.selection = cursor..cursor;
        self.selection_reversed = false;
        self.schedule_save(cx);
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    // -- UTF-16 plumbing for EntityInputHandler ------------------------------

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    // -- Mouse ---------------------------------------------------------------

    fn index_for_mouse_position(&self, position: &Point<Pixels>) -> Option<usize> {
        let bounds = self.last_bounds?;
        let local = bounds.localize(position)?;
        let mut y = px(0.);
        let last = self.last_lines.len().saturating_sub(1);
        for (ix, row) in self.last_line_heights.iter().enumerate() {
            if local.y <= y + *row || ix == last {
                let line = self.last_lines.get(ix)?.as_ref()?;
                let limit = line.text.len();
                let col = line.index_for_x(local.x).unwrap_or(limit).min(limit);
                return Some(self.line_start(ix) + col);
            }
            y += *row;
        }
        None
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        match self.index_for_mouse_position(&event.position) {
            Some(offset) if event.modifiers.shift => self.select_to(offset, cx),
            Some(offset) => self.move_to(offset, cx),
            None => {}
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            if let Some(offset) = self.index_for_mouse_position(&event.position) {
                self.select_to(offset, cx);
            }
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    // -- Actions -------------------------------------------------------------

    fn insert_newline(&mut self, _: &InsertNewline, _window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection.clone();
        self.replace_range(range, "\n", cx);
    }

    fn indent(&mut self, _: &Indent, _window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection.clone();
        self.replace_range(range, "  ", cx);
    }

    fn backspace(&mut self, _: &Backspace, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            let cursor = self.cursor_offset();
            let start = self.previous_boundary(cursor);
            self.replace_range(start..cursor, "", cx);
        } else {
            let range = self.selection.clone();
            self.replace_range(range, "", cx);
        }
    }

    fn delete(&mut self, _: &Delete, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            let cursor = self.cursor_offset();
            let end = self.next_boundary(cursor);
            self.replace_range(cursor..end, "", cx);
        } else {
            let range = self.selection.clone();
            self.replace_range(range, "", cx);
        }
    }

    fn move_horizontally(&mut self, rows: isize, select: bool, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let target = if rows < 0 {
            if self.selection.is_empty() {
                self.previous_boundary(cursor)
            } else {
                self.selection.start
            }
        } else {
            if self.selection.is_empty() {
                self.next_boundary(cursor)
            } else {
                self.selection.end
            }
        };
        if select {
            self.select_to(target, cx);
        } else {
            self.move_to(target, cx);
        }
    }

    fn move_vertically(&mut self, rows: isize, select: bool, cx: &mut Context<Self>) {
        let (line, col) = self.line_col(self.cursor_offset());
        let target_line = (line as isize + rows).clamp(0, self.line_count() as isize - 1) as usize;
        let line_len = self.lines()[target_line].len();
        let target = self.line_start(target_line) + col.min(line_len);
        if select {
            self.select_to(target, cx);
        } else {
            self.move_to(target, cx);
        }
    }

    fn move_left(&mut self, _: &MoveLeft, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_horizontally(-1, false, cx);
    }

    fn move_right(&mut self, _: &MoveRight, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_horizontally(1, false, cx);
    }

    fn move_up(&mut self, _: &MoveUp, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(-1, false, cx);
    }

    fn move_down(&mut self, _: &MoveDown, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(1, false, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_horizontally(-1, true, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_horizontally(1, true, cx);
    }

    fn select_up(&mut self, _: &SelectUp, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(-1, true, cx);
    }

    fn select_down(&mut self, _: &SelectDown, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(1, true, cx);
    }

    fn line_start_action(&mut self, _: &LineStart, _window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.line_col(self.cursor_offset());
        self.move_to(self.line_start(line), cx);
    }

    fn line_end_action(&mut self, _: &LineEnd, _window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.line_col(self.cursor_offset());
        let start = self.line_start(line);
        self.move_to(start + self.lines()[line].len(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            let text = self.content[self.selection.clone()].to_string();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            let text = self.content[self.selection.clone()].to_string();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            let range = self.selection.clone();
            self.replace_range(range, "", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let range = self.selection.clone();
            self.replace_range(range, &text, cx);
        }
    }

    fn save_action(&mut self, _: &Save, _window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
    }

    fn blur_to_viewer(&mut self, _: &BlurToViewer, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(viewer) = self.viewer.as_ref().and_then(|weak| weak.upgrade()) {
            // Back to the page column, so page keys work again.
            window.focus(&viewer.read(cx).pages_focus_handle(cx));
        }
    }
}

impl EntityInputHandler for NotesEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The platform's typing path. Either an explicit replacement range,
        // or the current selection.
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .unwrap_or_else(|| self.selection.clone());
        self.replace_range(range, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // No IME marking on this platform; behave like a plain replacement.
        self.replace_text_in_range(range_utf16, new_text, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Enough for IME popup positioning: the row of the range start.
        let range = self.range_from_utf16(&range_utf16);
        let (line, _) = self.line_col(range.start);
        let row = self.last_line_heights.get(line).copied()?;
        let mut y = px(0.);
        for height in self.last_line_heights[..line].iter() {
            y += *height;
        }
        Some(Bounds::new(
            point(bounds.left(), bounds.top() + y),
            size(bounds.size.width, row),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.index_for_mouse_position(&point)?;
        Some(self.offset_to_utf16(offset))
    }
}

impl Render for NotesEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        if self.preview {
            return preview_pane(&theme, &self.content, window, &self.scroll).into_any_element();
        }
        div()
            .id("notes-editor")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .text_sm()
            .text_color(theme.text)
            .on_action(cx.listener(Self::insert_newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::line_start_action))
            .on_action(cx.listener(Self::line_end_action))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::save_action))
            .on_action(cx.listener(Self::blur_to_viewer))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(
                div()
                    .id("notes-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p_2()
                    .child(NotesElement { editor: cx.entity() }),
            )
            .into_any_element()
    }
}

/// Rendered markdown: source markers hidden, block styles applied, and text
/// wrapped at the pane width.
fn preview_pane(
    theme: &Theme,
    source: &str,
    window: &Window,
    scroll: &ScrollHandle,
) -> impl IntoElement {
    let base_font = window.text_style().font();
    let base_size = window.text_style().font_size.to_pixels(window.rem_size());
    let raw_lines: Vec<&str> = source.split('\n').collect();
    let parsed = markdown::parse_document(source);

    let mut body = div().flex().flex_col().gap_2().p_3().w_full();
    for (index, line) in parsed.iter().enumerate() {
        let raw = raw_lines.get(index).copied().unwrap_or("");
        if let Some(child) = preview_line(theme, &base_font, base_size, raw, line) {
            body = body.child(child);
        }
    }

    div()
        .id("notes-preview")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .bg(theme.surface)
        .text_color(theme.text)
        .text_sm()
        .child(body)
}

/// One rendered source line. Returns `None` for fence markers, which should
/// not appear in a rendered view.
fn preview_line(
    theme: &Theme,
    base_font: &Font,
    base_size: Pixels,
    raw: &str,
    line: &markdown::Line,
) -> Option<AnyElement> {
    use markdown::{BlockKind, InlineStyle};

    if line.kind == BlockKind::Fence {
        return None;
    }

    let code = line.kind == BlockKind::Code;
    let quote = line.kind == BlockKind::Quote;
    let bullet = line.kind == BlockKind::Bullet;

    let mut text = String::new();
    let mut runs: Vec<TextRun> = Vec::new();

    if bullet {
        let marker = "• ";
        text.push_str(marker);
        runs.push(TextRun {
            len: marker.len(),
            font: base_font.clone(),
            color: theme::translucent(theme.text_muted, 0.9),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }

    for inline in &line.inlines {
        // Markers (`**`, `#`, `` ` ``, `-`) are source syntax, not content.
        if inline.style == InlineStyle::Marker {
            continue;
        }
        let Some(fragment) = raw.get(inline.start..inline.end) else {
            continue;
        };
        if fragment.is_empty() {
            continue;
        }

        let mut font = base_font.clone();
        match (line.kind, inline.style) {
            (BlockKind::Heading { .. }, _) => font.weight = FontWeight::BOLD,
            (_, InlineStyle::Bold) => font.weight = FontWeight::BOLD,
            (_, InlineStyle::Italic) => font.style = FontStyle::Italic,
            _ => {}
        }
        let color = if quote {
            theme.text_muted.into()
        } else if code || inline.style == InlineStyle::Code {
            theme.accent.into()
        } else {
            theme.text.into()
        };
        let background = (code || inline.style == InlineStyle::Code)
            .then(|| theme::translucent(theme.text, 0.08));

        text.push_str(fragment);
        runs.push(TextRun {
            len: fragment.len(),
            font,
            color,
            background_color: background,
            underline: None,
            strikethrough: None,
        });
    }

    if text.is_empty() {
        // A blank source line becomes vertical rhythm rather than an empty
        // text row.
        return Some(div().h(px(base_size.to_f64() as f32 * 0.6)).into_any_element());
    }

    let size = px(base_size.to_f64() as f32 * line.size_scale());
    let styled = StyledText::new(text).with_runs(runs);
    let mut row = div()
        .w_full()
        .min_w_0()
        .text_size(size)
        .child(styled);

    if quote {
        row = row
            .pl_3()
            .border_l_2()
            .border_color(theme.accent)
            .text_color(theme.text_muted);
    }
    if code {
        row = row
            .px_2()
            .py_1()
            .rounded_sm()
            .bg(theme::translucent(theme.text, 0.05));
    }

    Some(row.into_any_element())
}

impl Focusable for NotesEditor {
    fn focus_handle(&self, _cx: &App) -> gpui::FocusHandle {
        self.focus_handle.clone()
    }
}

/// Everything the element needs between prepaint and paint.
struct NotesPrepaint {
    lines: Vec<Option<ShapedLine>>,
    row_heights: Vec<Pixels>,
    selection: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
}

/// The text surface: shapes every line with markdown styling and paints
/// selection + cursor. Model directly on gpui's `input` example element.
struct NotesElement {
    editor: Entity<NotesEditor>,
}

impl IntoElement for NotesElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for NotesElement {
    type RequestLayoutState = ();
    type PrepaintState = NotesPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // Height is the sum of per-line row heights (headings are taller).
        let editor = self.editor.read(cx);
        let parsed = markdown::parse_document(&editor.content);
        let mut height = window
            .line_height()
            * parsed
                .iter()
                .map(|line| line.size_scale())
                .sum::<f32>();
        height = height.max(window.line_height());

        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = height.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = Theme::dark();
        let editor = self.editor.read(cx);
        let content = editor.content.clone();
        let selection = editor.selection.clone();
        let cursor = editor.cursor_offset();

        let style = window.text_style();
        let base_font = style.font();
        let base_size = style.font_size.to_pixels(window.rem_size());
        let base_row = window.line_height();
        let base_color = style.color;

        let raw_lines: Vec<&str> = content.split('\n').collect();
        let parsed = markdown::parse_document(&content);

        let mut lines = Vec::with_capacity(parsed.len());
        let mut row_heights = Vec::with_capacity(parsed.len());
        let mut selection_quads = Vec::new();
        let mut cursor_quad = None;
        let mut y = bounds.top();

        for (ix, md_line) in parsed.iter().enumerate() {
            let raw = raw_lines.get(ix).copied().unwrap_or("");
            let line_start: usize = raw_lines[..ix].iter().map(|l| l.len() + 1).sum();
            let row = base_row * md_line.size_scale();

            // Runs tile the raw line exactly (markers included).
            let mut runs = Vec::new();
            for inline in &md_line.inlines {
                if inline.start >= inline.end {
                    continue;
                }
                runs.push(TextRun {
                    len: inline.end - inline.start,
                    font: styled_font(&base_font, md_line.kind, inline.style),
                    color: styled_color(&theme, base_color, md_line.kind, inline.style),
                    background_color: code_background(inline.style),
                    underline: None,
                    strikethrough: None,
                });
            }
            if runs.is_empty() {
                runs.push(TextRun {
                    len: raw.len(),
                    font: base_font.clone(),
                    color: styled_color(&theme, base_color, md_line.kind, markdown::InlineStyle::Normal),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }

            let shaped = window
                .text_system()
                .shape_line(SharedString::from(raw.to_string()), base_size * md_line.size_scale(), &runs, None);

            // Selection quads for the part of the selection on this line.
            let line_end = line_start + raw.len();
            let sel_from = selection.start.max(line_start);
            let sel_to = selection.end.min(line_end);
            if sel_to > sel_from {
                let x0 = shaped.x_for_index(sel_from - line_start);
                let x1 = shaped.x_for_index(sel_to - line_start);
                selection_quads.push(fill(
                    Bounds::from_corners(
                        point(bounds.left() + x0, y),
                        point(bounds.left() + x1, y + row),
                    ),
                    theme::translucent(theme.accent, theme::SELECTION_ALPHA),
                ));
            }

            // Cursor, if it rests on this line.
            if cursor_quad.is_none() && (line_start..=line_end).contains(&cursor) {
                let col = (cursor - line_start).min(raw.len());
                let x = shaped.x_for_index(col);
                cursor_quad = Some(fill(
                    Bounds::new(point(bounds.left() + x, y), size(px(2.), row)),
                    theme.text,
                ));
            }

            if raw.is_empty() {
                lines.push(None);
            } else {
                lines.push(Some(shaped));
            }
            row_heights.push(row);
            y += row;
        }

        NotesPrepaint {
            lines,
            row_heights,
            selection: selection_quads,
            cursor: cursor_quad,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        for quad in prepaint.selection.drain(..) {
            window.paint_quad(quad);
        }

        let mut y = bounds.top();
        for (line, row) in prepaint.lines.iter().zip(prepaint.row_heights.iter()) {
            if let Some(line) = line {
                line.paint(point(bounds.left(), y), *row, window, cx).ok();
            }
            y += *row;
        }

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        // Stash the layout for mouse-to-offset mapping, like the input example.
        self.editor.update(cx, |editor, _| {
            editor.last_lines = std::mem::take(&mut prepaint.lines);
            editor.last_line_heights = std::mem::take(&mut prepaint.row_heights);
            editor.last_bounds = Some(bounds);
        });
    }
}

fn styled_font(base: &Font, kind: markdown::BlockKind, inline: markdown::InlineStyle) -> Font {
    let mut font = base.clone();
    match (kind, inline) {
        (markdown::BlockKind::Heading { .. }, _) => font.weight = FontWeight::BOLD,
        (markdown::BlockKind::Quote, _) => font.style = FontStyle::Italic,
        (_, markdown::InlineStyle::Bold) => font.weight = FontWeight::BOLD,
        (_, markdown::InlineStyle::Italic) => font.style = FontStyle::Italic,
        _ => {}
    }
    font
}

fn styled_color(
    theme: &Theme,
    base: gpui::Hsla,
    kind: markdown::BlockKind,
    inline: markdown::InlineStyle,
) -> gpui::Hsla {
    use markdown::{BlockKind, InlineStyle};
    match (kind, inline) {
        (_, InlineStyle::Marker) => theme::translucent(theme.text_muted, 0.7),
        (BlockKind::Quote, _) => theme.text_muted.into(),
        (BlockKind::Fence, _) => theme::translucent(theme.text_muted, 0.7),
        (BlockKind::Code, _) => theme.accent.into(),
        (_, InlineStyle::Code) => theme.accent.into(),
        (_, InlineStyle::Bold) | (_, InlineStyle::Italic) => base,
        (BlockKind::Normal, InlineStyle::Normal) => base,
        (BlockKind::Heading { .. }, _) | (BlockKind::Bullet, _) => base,
    }
}

fn code_background(inline: markdown::InlineStyle) -> Option<gpui::Hsla> {
    match inline {
        markdown::InlineStyle::Code => Some(gpui::white().opacity(0.08)),
        _ => None,
    }
}
