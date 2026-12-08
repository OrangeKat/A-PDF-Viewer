//! The custom titlebar used on Windows and macOS.
//!
//! One 38 px strip carries the whole app chrome: the product name, the
//! document title, every toolbar control, and the minimize / maximize /
//! close buttons. The title area is the drag handle. Window buttons sit
//! flush against the top-right corner, with no dead band.
//!
//! Dragging and maximize/restore go through [`crate::win32`] on Windows:
//! gpui's portable `start_window_move` is a no-op there and `zoom` only ever
//! maximizes.

use gpui::{AnyElement, Context, MouseButton, MouseUpEvent, Window, div, prelude::*, px};

use crate::{
    theme::{self, Theme},
    toolbar::{self, ToolbarState},
    update,
    viewer::PdfViewer,
};

/// Height of the titlebar, matching the standalone toolbar's visual weight.
pub const HEIGHT: f32 = 38.0;

/// Width of each window control. Slightly wider than a text button so the
/// close target is comfortable to hit.
const WINDOW_BUTTON_WIDTH: f32 = 46.0;

/// Renders the merged titlebar and controls.
pub fn render(
    theme: &Theme,
    state: &ToolbarState<'_>,
    cx: &mut Context<PdfViewer>,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        // Left padding only: the window buttons sit flush against the
        // window's top-right corner, with no dead band beside them.
        .pl(px(12.))
        .h(px(HEIGHT))
        .flex_none()
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        // Drag handle: product name plus document title. A click starts the
        // native window move; a double click maximizes or restores.
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .overflow_x_hidden()
                .on_mouse_down(MouseButton::Left, cx.listener(PdfViewer::titlebar_drag))
                .child(
                    div()
                        .flex_none()
                        .text_color(theme.text_muted)
                        .child(format!("APV v{}", update::current_version())),
                )
                .child(toolbar::title_zone(theme, state)),
        )
        .child(toolbar::controls(theme, state, cx))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .h_full()
                .flex_none()
                .child(window_button(
                    theme,
                    "−",
                    false,
                    cx,
                    PdfViewer::window_minimize,
                ))
                .child(window_button(
                    theme,
                    "□",
                    false,
                    cx,
                    PdfViewer::window_zoom,
                ))
                .child(window_button(
                    theme,
                    "✕",
                    true,
                    cx,
                    PdfViewer::window_close,
                )),
        )
        .into_any_element()
}

/// A titlebar window control.
///
/// `close` gets the conventional red hover with a dark glyph for contrast;
/// the other two use a subtle lighter surface. Click handling is routed back
/// to the viewer so the platform-specific behavior lives in one place.
fn window_button(
    theme: &Theme,
    label: &'static str,
    close: bool,
    cx: &mut Context<PdfViewer>,
    on_click: impl Fn(&mut PdfViewer, &MouseUpEvent, &mut Window, &mut Context<PdfViewer>) + 'static,
) -> AnyElement {
    let listener = cx.listener(on_click);
    let hover_bg = if close {
        theme::translucent(theme.error, 1.0)
    } else {
        theme::translucent(theme.text, 0.10)
    };
    let hover_fg = if close { theme.background } else { theme.text };

    div()
        .flex_none()
        .w(px(WINDOW_BUTTON_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.text_muted)
        .hover(move |this| this.bg(hover_bg).text_color(hover_fg))
        .on_mouse_up(MouseButton::Left, listener)
        .child(label)
        .into_any_element()
}
