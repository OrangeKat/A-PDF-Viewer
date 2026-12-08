//! The presentation window: a second gpui window that shows only the PDF -
//! one full page at a time, like a slide deck.
//!
//! Open it with `F5` (or the toolbar button) and screen-share *that window*
//! while you keep the main window - with notes - for yourself. It opens
//! fullscreen on the current monitor; `F11` toggles back to a window. The
//! deck follows the presenter's page: scrolling or paging in the main window
//! moves the audience view on page boundaries only, never as a partial
//! scroll. The mouse wheel and page keys work here too, and drive the main
//! window. `Esc` closes it.

use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding, Render, ScrollWheelEvent,
    Subscription, Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, size,
};

use crate::{
    page::{self, PagePaint},
    theme::Theme,
    viewer::{NextPage, PdfViewer, PreviousPage},
};

actions!(presentation, [Close, ToggleFullscreen]);

pub const KEY_CONTEXT: &str = "Presentation";

/// Margin around the page in the presentation window.
const PRESENTATION_MARGIN_PX: f32 = 24.0;
/// Wheel events closer together than this count as one gesture.
const WHEEL_DEBOUNCE: Duration = Duration::from_millis(180);

pub struct PresentationView {
    viewer: Entity<PdfViewer>,
    focus_handle: FocusHandle,
    /// Last time a wheel gesture stepped a page (debounce).
    last_wheel: Option<Instant>,
    /// Re-renders this window when the presenter changes. Held (not
    /// detached) so the observer is cancelled when the window closes.
    _viewer_observer: Subscription,
}

impl PresentationView {
    pub fn new(viewer: Entity<PdfViewer>, cx: &mut Context<Self>) -> Self {
        // Re-render whenever the presenter's state changes (document, page,
        // highlights, notes visibility...). The page lookup happens in
        // `render`, so this only has to invalidate.
        let viewer_observer = cx.observe(&viewer, |_, _, cx| cx.notify());

        Self {
            viewer,
            focus_handle: cx.focus_handle(),
            last_wheel: None,
            _viewer_observer: viewer_observer,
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
            KeyBinding::new("f11", ToggleFullscreen, Some(KEY_CONTEXT)),
        ]);
    }

    /// Wheel = page step (debounced), never a continuous scroll: the
    /// audience view behaves like a slide deck.
    fn on_wheel(&mut self, event: &ScrollWheelEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let delta_y = event.delta.pixel_delta(px(30.)).y;
        if delta_y == px(0.) {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last_wheel {
            if now.duration_since(last) < WHEEL_DEBOUNCE {
                self.last_wheel = Some(now);
                return;
            }
        }
        self.last_wheel = Some(now);

        // Positive deltas scroll up (towards earlier pages).
        let step = if delta_y < px(0.) { 1 } else { -1 };
        self.viewer.update(cx, |viewer, cx| viewer.step_page(step, cx));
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

    fn toggle_fullscreen(
        &mut self,
        _: &ToggleFullscreen,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.toggle_fullscreen();
    }
}

impl Render for PresentationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let viewport = window.viewport_size();

        let content = {
            let viewer = self.viewer.read(cx);
            match viewer.document() {
                Some(doc) => {
                    let index = viewer.visible_page().min(doc.page_count().saturating_sub(1));
                    let info = doc.pages()[index];
                    // Fit the whole page (like a slide), never cropped.
                    let aspect = info.width_pt / info.height_pt;
                    let available_width =
                        viewport.width.to_f64() as f32 - 2.0 * PRESENTATION_MARGIN_PX;
                    let available_height =
                        viewport.height.to_f64() as f32 - 2.0 * PRESENTATION_MARGIN_PX;
                    let width = (available_height * aspect)
                        .min(available_width)
                        .max(100.0);

                    let paint = PagePaint {
                        highlights: PdfViewer::highlights_for(&viewer.all_highlights(), index),
                        selection: Vec::new(),
                        preview: Vec::new(),
                        bounds_sink: None, // read-only window: never record bounds
                        cursor: gpui::CursorStyle::Arrow,
                    };
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(page::page(doc, index, width, &paint, &theme))
                        .into_any_element()
                }
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_muted)
                    .child("Nothing to share yet: open a PDF in the main window")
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
            .on_action(cx.listener(Self::toggle_fullscreen))
            .on_scroll_wheel(cx.listener(Self::on_wheel))
            .child(content)
    }
}

impl Focusable for PresentationView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Window options for the presentation window. It opens fullscreen on the
/// current monitor; `F11` toggles back to a window (restoring roughly a
/// slide-sized 900x1100 window) and `Esc` closes it.
pub fn window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(900.), px(1100.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Fullscreen(bounds)),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some("Presentation - APV".into()),
            ..Default::default()
        }),
        window_min_size: Some(size(px(400.), px(500.))),
        ..Default::default()
    }
}
