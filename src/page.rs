//! One PDF page as a UI element.

use std::sync::Arc;

use gpui::{AnyElement, RenderImage, div, img, prelude::*, px};

use crate::{pdf::Document, theme::Theme};

/// An element for page `index` of `doc`, `width_px` pixels wide.
///
/// Takes `&mut Document` so the page cache can be filled during layout.
/// Falls back to a placeholder when rendering fails (missing pdfium, corrupt
/// page, ...) so one bad page never takes down the whole view.
// TODO(loading): the first frame of a page renders synchronously on the UI
// thread; see `pdf::render` for the background/progressive plan.
pub fn page(doc: &mut Document, index: usize, width_px: f32, theme: &Theme) -> AnyElement {
    let info = doc.pages()[index];
    let width = px(width_px);
    let height = px(info.height_at_width(width_px));

    match doc.render_page(index, width_px.round() as i32) {
        Ok(image) => rendered(image, width, height),
        Err(error) => failed(index, error.to_string(), width, height, theme),
    }
}

fn rendered(image: Arc<RenderImage>, width: gpui::Pixels, height: gpui::Pixels) -> AnyElement {
    div()
        .flex_none()
        .w(width)
        .h(height)
        .overflow_hidden()
        .rounded_sm()
        .shadow_lg()
        .child(img(image).size_full())
        .into_any_element()
}

fn failed(
    index: usize,
    error: String,
    width: gpui::Pixels,
    height: gpui::Pixels,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex_none()
        .w(width)
        .h(height)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded_sm()
        .border_1()
        .border_dashed()
        .border_color(theme.border)
        .bg(theme.surface)
        .child(
            div()
                .text_xl()
                .text_color(theme.text_muted)
                .child(format!("Page {}", index + 1)),
        )
        .child(div().text_color(theme.error).child(error))
        .into_any_element()
}
