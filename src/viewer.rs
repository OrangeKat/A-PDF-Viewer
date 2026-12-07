//! The root view: document state, scrolling, zoom, and key handling.
//!
//! Layout: a toolbar on top, a single scrollable column of pages below.
//! Pages are centered horizontally and rendered at
//! `BASE_PAGE_WIDTH_PX * zoom` pixels wide.
//!
//! All keybindings are declared in [`PdfViewer::init`] and scoped to
//! [`KEY_CONTEXT`], which the root element adopts in [`Render::render`].

use std::path::PathBuf;

use gpui::{
    App, AsyncApp, Context, FocusHandle, Focusable, KeyBinding, PathPromptOptions, Render,
    ScrollHandle, WeakEntity, Window, actions, div, point, prelude::*, px,
};

use crate::{page, pdf::Document, theme::Theme, toolbar};

actions!(
    pdf_viewer,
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
        Quit,
    ]
);

/// Key context adopted by the root element; all bindings in `init` are
/// scoped to it.
pub const KEY_CONTEXT: &str = "PdfViewer";

/// Pages render `BASE_PAGE_WIDTH_PX * zoom` pixels wide.
///
/// TODO: a proper fit-to-width mode, driven by the actual viewport width
/// (`window.viewport_size()`) and recomputed on resize.
const BASE_PAGE_WIDTH_PX: f32 = 800.0;
/// Vertical gap between pages. Must match the `.gap_3()` on the page column.
const PAGE_GAP_PX: f32 = 12.0;
/// Fallback scroll step when the viewport height isn't known yet.
const MIN_SCROLL_STEP_PX: f32 = 120.0;

const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 8.0;
const ZOOM_STEP: f32 = 1.25;

/// The root view. Owns everything the user interacts with.
pub struct PdfViewer {
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    document: Option<Document>,
    zoom: f32,
    error: Option<String>,
}

impl PdfViewer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            document: None,
            zoom: 1.0,
            error: None,
        }
    }

    /// Registers the default keybindings. Called once at startup.
    pub fn init(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("ctrl-o", OpenFile, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-=", ZoomIn, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-shift-=", ZoomIn, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl--", ZoomOut, Some(KEY_CONTEXT)),
            KeyBinding::new("ctrl-0", ResetZoom, Some(KEY_CONTEXT)),
            KeyBinding::new("down", ScrollDown, Some(KEY_CONTEXT)),
            KeyBinding::new("up", ScrollUp, Some(KEY_CONTEXT)),
            KeyBinding::new("j", ScrollDown, Some(KEY_CONTEXT)),
            KeyBinding::new("k", ScrollUp, Some(KEY_CONTEXT)),
            KeyBinding::new("space", NextPage, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-space", PreviousPage, Some(KEY_CONTEXT)),
            KeyBinding::new("pagedown", NextPage, Some(KEY_CONTEXT)),
            KeyBinding::new("pageup", PreviousPage, Some(KEY_CONTEXT)),
            KeyBinding::new("right", NextPage, Some(KEY_CONTEXT)),
            KeyBinding::new("left", PreviousPage, Some(KEY_CONTEXT)),
            KeyBinding::new("g", FirstPage, Some(KEY_CONTEXT)),
            KeyBinding::new("home", FirstPage, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-g", LastPage, Some(KEY_CONTEXT)),
            KeyBinding::new("end", LastPage, Some(KEY_CONTEXT)),
        ]);
        // Quit works from anywhere (no context), like a proper app action.
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("ctrl-q", Quit, None)]);
    }

    // -- Public state --------------------------------------------------------

    /// Opens `path` and swaps it in as the current document.
    pub fn load_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match Document::open(&path) {
            Ok(document) => self.set_document(document),
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn set_document(&mut self, document: Document) {
        self.document = Some(document);
        self.error = None;
        self.zoom = 1.0;
        self.scroll.set_offset(point(px(0.), px(0.)));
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

    fn scrolled_by(&self) -> f32 {
        // gpui scroll offsets grow negative as you scroll down.
        -(self.scroll.offset().y.to_f64() as f32)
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
        cx.spawn(async move |viewer: WeakEntity<PdfViewer>, cx: &mut AsyncApp| {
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
                        Ok(document) => viewer.set_document(document),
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
            let within_page = ((scrolled - old_top) / info.height_at_width(old_width))
                .clamp(0.0, 1.0);
            let new_top =
                Self::page_top(doc, current, new_width) + within_page * info.height_at_width(new_width);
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
        if let Some(doc) = self.document.as_ref() {
            let page_width = self.page_width();
            let current = Self::current_page(doc, self.scrolled_by(), page_width);
            let target = (current + 1).min(doc.page_count().saturating_sub(1));
            let top = Self::page_top(doc, target, page_width);
            self.scroll.set_offset(point(px(0.), px(-top)));
            cx.notify();
        }
    }

    fn previous_page(&mut self, _: &PreviousPage, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.document.as_ref() {
            let page_width = self.page_width();
            let current = Self::current_page(doc, self.scrolled_by(), page_width);
            let target = current.saturating_sub(1);
            let top = Self::page_top(doc, target, page_width);
            self.scroll.set_offset(point(px(0.), px(-top)));
            cx.notify();
        }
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
}

fn scroll_step(window: &Window) -> f32 {
    ((window.viewport_size().height.to_f64() as f32) / 3.0).max(MIN_SCROLL_STEP_PX)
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

        let content = match self.document.as_mut() {
            Some(doc) => {
                let count = doc.page_count();
                let mut pages = div()
                    .id("pages")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .py_3();
                // TODO(perf): every page is laid out eagerly. For very large
                // documents, virtualize: gpui's `uniform_list`/`list`, or a
                // windowed range around the current page computed from the
                // scroll offset and page geometry.
                for index in 0..count {
                    pages = pages.child(page::page(doc, index, page_width, &theme));
                }
                pages.into_any_element()
            }
            None => empty_state(&theme).into_any_element(),
        };

        div()
            .id("pdf-viewer")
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
            .child(toolbar::render(
                &theme,
                &title,
                page_indicator,
                self.zoom,
                self.error.as_deref(),
            ))
            .child(content)
    }
}

impl Focusable for PdfViewer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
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
