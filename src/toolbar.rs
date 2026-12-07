//! The top bar: document name, position, zoom level, and errors.

use gpui::{div, prelude::*};

use crate::theme::Theme;

/// Renders the toolbar.
///
/// `page` is the 1-based (current, total) indicator, `zoom` is the zoom
/// multiplier, and `error` (if any) takes the place of the title so failures
/// are impossible to miss.
pub fn render(
    theme: &Theme,
    title: &str,
    page: Option<(usize, usize)>,
    zoom: f32,
    error: Option<&str>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_4()
        .px_4()
        .py_2()
        .flex_none()
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        // Left: title, or the error explaining why there isn't one.
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_x_hidden()
                .child(match error {
                    Some(error) => div().text_color(theme.error).child(error.to_string()),
                    None => div().child(title.to_string()),
                }),
        )
        // Right: position and zoom.
        .child(hint(
            theme,
            match page {
                Some((current, total)) => format!("{current} / {total}"),
                None => "— / —".to_string(),
            },
        ))
        .child(badge(theme, format!("{zoom:.0}%")))
        // The one key worth advertising in the UI itself.
        .child(hint(theme, "Ctrl+O".to_string()))
}

fn hint(theme: &Theme, text: String) -> impl IntoElement {
    div()
        .flex_none()
        .text_color(theme.text_muted)
        .child(text)
}

/// An accented readout (the zoom level).
fn badge(theme: &Theme, text: String) -> impl IntoElement {
    div().flex_none().text_color(theme.accent).child(text)
}
