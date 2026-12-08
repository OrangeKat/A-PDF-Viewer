//! The presentation window: a second gpui window that shows only the PDF,
//! fit to its width, tracking whatever page the presenter is on.
//!
//! Open it with `F5` (or the toolbar button) and screen-share *that window*
//! while you keep the main window — with notes — for yourself. It shares all
//! state through the viewer entity: pages, zoom-free layout, highlights.
//! `Esc` closes it; page keys work in either window.

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding, Render, ScrollHandle,
    Window, WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size,
};

use crate::{
    page::{self, PagePaint},
    theme::Theme,
    viewer::{NextPage, PdfViewer, PreviousPage},
};

actions!(presentation, [Close]);

pub const KEY_CONTEXT: &str = "Presentation";

/// Margin around pages in the presentation window.
const PRESENTATION_MARGIN_PX: f32 = 24.0;

pub struct PresentationView {
    viewer: Entity<PdfViewer>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The presenter's page we are synced to.
    page: usize,
    /// Page width of this window's fit-to-width layout, captured at render
    /// time so the observe callback can use it for offset math.
    page_width: f32,
}

impl PresentationView {
    pub fn new(viewer: Entity<PdfViewer>, cx: &mut Context<Self>) -> Self {
        // Follow the presenter: whenever the viewer changes, re-sync to its
        // current page. Covers keyboard paging and wheel scrolling (the
        // viewer notifies on wheel events for exactly this reason).
        cx.observe(&viewer, |this, viewer, cx| {
            let page = viewer.read(cx).visible_page();
            if page != this.page {
                this.page = page;
                let top = this.page_top_for(viewer.read(cx), page, this.page_width);
                this.scroll.set_offset(point(px(0.), px(-top)));
            }
            cx.notify();
        })
        .detach();

        Self {
            viewer,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            page: 0,
            page_width: 800.0,
        }
    }

    /// Registers the presentation window's keybindings.
    pub fn init(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("space", NextPage, Some(KEY_CONTEXT)),
            KeyBinding::new("pagedown", NextPage, Some(KEY_CONTEXT)),
            KeyBinding::new("right", NextPage, Some(KEY_CONTEXT)),
            KeyBinding::new("shift-space", PreviousPage, Some(KEY_CONTEXT)),
            KeyBinding::new("pageup", PreviousPage, Some(KEY_CONTEXT)),
            KeyBinding::new("left", PreviousPage, Some(KEY_CONTEXT)),
            KeyBinding::new("escape", Close, Some(KEY_CONTEXT)),
        ]);
    }

    /// Content-space y offset of a page's top edge at this window's width.
    fn page_top_for(&self, viewer: &PdfViewer, page: usize, width: f32) -> f32 {
        let Some(doc) = viewer.document() else { return 0.0 };
        let mut top = 0.0;
        for info in &doc.pages()[..page] {
            top += info.height_at_width(width) + crate::viewer::PAGE_GAP_PX;
        }
        top
    }

    fn next_page(&mut self, _: &NextPage, _window: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, |viewer, cx| viewer.step_page(1, cx));
    }

    fn previous_page(&mut self, _: &PreviousPage, _window: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, |viewer, cx| viewer.step_page(-1, cx));
    }

    fn close(&mut self, _: &Close, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }
}

impl Render for PresentationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();

        // Fit to this window's width.
        let viewport = window.viewport_size();
        let width = (viewport.width.to_f64() as f32 - 2.0 * PRESENTATION_MARGIN_PX).max(200.0);
        self.page_width = width;

        // Building the pages only needs a shared borrow of the viewer: page
        // rasterization goes through the document's interiorly-mutable cache,
        // so a second window can render without re-entering this entity.
        let content = {
            let viewer = self.viewer.read(cx);
            match viewer.document() {
                Some(doc) => {
                    let count = doc.page_count();
                    let viewport_height = window.viewport_size().height.to_f64() as f32;
                    let scrolled = -(self.scroll.offset().y.to_f64() as f32);
                    let visible =
                        PdfViewer::visible_page_range(doc.pages(), width, scrolled, viewport_height);
                    let mut column = div()
                        .id("presentation-pages")
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .py_3();
                    for index in 0..count {
                        if visible.contains(&index) {
                            let paint = PagePaint {
                                highlights: PdfViewer::highlights_for(
                                    &viewer.all_highlights(),
                                    index,
                                ),
                                preview: None,
                                bounds_sink: None, // read-only window: never record bounds
                                highlighting: false,
                            };
                            column = column.child(page::page(doc, index, width, &paint, &theme));
                        } else {
                            column = column.child(page::placeholder(doc, index, width, &theme));
                        }
                    }
                    column.into_any_element()
                }
                None => div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_muted)
                    .child("Nothing to share yet — open a PDF in the main window")
                    .into_any_element(),
            }
        };

        div()
            .id("presentation")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_sm()
            .on_action(cx.listener(Self::next_page))
            .on_action(cx.listener(Self::previous_page))
            .on_action(cx.listener(Self::close))
            .child(content)
    }
}

impl Focusable for PresentationView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Window options for opening a presentation window, centered on screen.
pub fn window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(900.), px(1100.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some("Presentation — APV".into()),
            ..Default::default()
        }),
        window_min_size: Some(size(px(400.), px(500.))),
        ..Default::default()
    }
}
