//! One PDF page as a UI element.
//!
//! The page is a relative box: the rendered image underneath, and an
//! absolutely-positioned canvas on top that paints highlight quads and (in
//! interactive windows) records the page's on-screen bounds so mouse
//! coordinates can be mapped into page fractions.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    MouseButton, Pixels, canvas, div, img, prelude::*, px,
};

use crate::{highlight::HighlightRect, pdf::Document, theme::Theme, viewer::PdfViewer};

/// Bounds of each page as laid out in the *current window*, updated every
/// paint. Shared between the viewer and its page elements.
pub type PageBoundsMap = Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>;

/// Everything a page needs to paint besides the document itself.
pub struct PagePaint {
    /// Committed highlights for this page.
    pub highlights: Vec<HighlightRect>,
    /// The in-progress drag preview (text-snapped quads, or one free rect).
    pub preview: Vec<HighlightRect>,
    /// Where to record this page's bounds (interactive windows only).
    pub bounds_sink: Option<PageBoundsMap>,
    /// Whether the highlighter tool is active (drives the cursor).
    pub highlighting: bool,
}

/// A non-interactive page (the presentation window).
pub fn page(
    doc: &Document,
    index: usize,
    width: f32,
    paint: &PagePaint,
    theme: &Theme,
) -> AnyElement {
    render_page(doc, index, width, paint, theme, None)
}

/// A page that draws highlights and reports mouse input to the viewer.
pub fn interactive_page(
    doc: &Document,
    index: usize,
    width: f32,
    paint: &PagePaint,
    cx: &mut Context<PdfViewer>,
    theme: &Theme,
) -> AnyElement {
    let cursor = if paint.highlighting {
        CursorStyle::Crosshair
    } else {
        CursorStyle::Arrow
    };

    let mouse = MouseHandlers {
        left_down: Box::new(cx.listener(
            move |viewer: &mut PdfViewer, event: &MouseDownEvent, window, cx| {
                viewer.page_mouse_down(index, event, window, cx)
            },
        )),
        right_down: Box::new(cx.listener(
            move |viewer: &mut PdfViewer, event: &MouseDownEvent, _window, cx| {
                viewer.page_right_click(index, event, cx)
            },
        )),
        on_move: Box::new(cx.listener(
            move |viewer: &mut PdfViewer, event: &MouseMoveEvent, _window, cx| {
                viewer.page_mouse_move(event, cx)
            },
        )),
        left_up: Box::new(cx.listener(
            move |viewer: &mut PdfViewer, _event: &MouseUpEvent, _window, cx| {
                viewer.page_mouse_up(cx)
            },
        )),
        left_up_out: Box::new(cx.listener(
            move |viewer: &mut PdfViewer, _event: &MouseUpEvent, _window, cx| {
                viewer.page_mouse_up(cx)
            },
        )),
    };

    render_page(doc, index, width, paint, theme, Some((cursor, mouse)))
}

/// The mouse listeners an interactive page forwards to the viewer.
struct MouseHandlers {
    left_down: Box<dyn Fn(&MouseDownEvent, &mut gpui::Window, &mut App) + 'static>,
    right_down: Box<dyn Fn(&MouseDownEvent, &mut gpui::Window, &mut App) + 'static>,
    on_move: Box<dyn Fn(&MouseMoveEvent, &mut gpui::Window, &mut App) + 'static>,
    left_up: Box<dyn Fn(&MouseUpEvent, &mut gpui::Window, &mut App) + 'static>,
    left_up_out: Box<dyn Fn(&MouseUpEvent, &mut gpui::Window, &mut App) + 'static>,
}

fn render_page(
    doc: &Document,
    index: usize,
    width: f32,
    paint: &PagePaint,
    theme: &Theme,
    mouse: Option<(CursorStyle, MouseHandlers)>,
) -> AnyElement {
    let info = doc.pages()[index];
    let width_px = px(width);
    let height_px = px(info.height_at_width(width));

    match doc.render_page(index, width.round() as i32) {
        Ok(image) => {
            let mut element = div()
                .flex_none()
                .relative()
                .w(width_px)
                .h(height_px)
                .overflow_hidden()
                .rounded_sm()
                .shadow_lg()
                .child(img(image).size_full());

            if let Some((cursor, handlers)) = mouse {
                element = element
                    .cursor(cursor)
                    .on_mouse_down(MouseButton::Left, handlers.left_down)
                    .on_mouse_down(MouseButton::Right, handlers.right_down)
                    .on_mouse_move(handlers.on_move)
                    .on_mouse_up(MouseButton::Left, handlers.left_up)
                    .on_mouse_up_out(MouseButton::Left, handlers.left_up_out);
            }

            element
                .child(canvas_overlay(
                    index,
                    &paint.highlights,
                    &paint.preview,
                    paint.bounds_sink.clone(),
                ))
                .into_any_element()
        }
        Err(error) => failed(index, error.to_string(), width_px, height_px, theme),
    }
}

/// The absolute overlay: paints highlight quads over the page and records
/// the page's on-screen bounds for mouse hit-testing.
fn canvas_overlay(
    index: usize,
    quads: &[HighlightRect],
    preview: &[HighlightRect],
    bounds_sink: Option<PageBoundsMap>,
) -> impl IntoElement {
    let mut all: Vec<HighlightRect> = quads.to_vec();
    all.extend_from_slice(preview);

    canvas(
        move |bounds, _window, _cx| bounds,
        move |bounds, _prepaint, window, _cx| {
            if let Some(sink) = &bounds_sink {
                sink.borrow_mut().insert(index, bounds);
            }
            for quad in &all {
                window.paint_quad(quad.quad_in(&bounds));
            }
        },
    )
    // Pin to the page's top-left explicitly: without insets, an absolutely
    // positioned element lands at its *static* position (below the image),
    // where the page's `overflow_hidden` clips it away.
    .absolute()
    .left_0()
    .top_0()
    .size_full()
}

/// A sized, non-rasterizing stand-in for a page outside the visible range.
/// Keeps the column's total height (and therefore scroll math) exact while
/// only the pages near the viewport are rendered.
pub fn placeholder(doc: &Document, index: usize, width: f32, theme: &Theme) -> AnyElement {
    let info = doc.pages()[index];
    div()
        .flex_none()
        .w(px(width))
        .h(px(info.height_at_width(width)))
        .rounded_sm()
        .shadow_lg()
        .bg(theme.page_placeholder)
        .into_any_element()
}

fn failed(
    index: usize,
    error: String,
    width: Pixels,
    height: Pixels,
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
