//! The toolbar: tool selection, highlighter swatches, page position, zoom,
//! and the notes/present controls.
//!
//! On platforms with a custom titlebar (Windows/macOS) the viewer merges
//! these controls into the titlebar row instead of rendering a separate bar;
//! see [`render`] vs [`controls`].

use gpui::{Context, MouseButton, MouseUpEvent, Rgba, SharedString, Window, div, prelude::*, px};

use crate::{
    theme::{self, Theme},
    viewer::{PdfViewer, Tool},
};

/// Everything the toolbar needs to know. Snapshotted by the caller so this
/// module never borrows the viewer's state directly.
pub struct ToolbarState<'a> {
    pub title: &'a str,
    pub page: Option<(usize, usize)>,
    pub zoom: f32,
    pub error: Option<&'a str>,
    pub tool: Tool,
    pub highlight_color: Rgba,
    pub notes_open: bool,
    /// Running version, from git (see `build.rs`).
    pub version: &'a str,
    /// Self-updater status line, if any.
    pub update_status: Option<&'a str>,
    /// Newer version offered by the update channel, if any.
    pub update_available: Option<&'a str>,
    /// Short status line (export/save feedback).
    pub status: Option<&'a str>,
}

/// Renders the standalone toolbar. `cx` is the viewer's context, used to
/// wire button clicks back into it.
pub fn render(
    theme: &Theme,
    state: &ToolbarState<'_>,
    cx: &mut Context<PdfViewer>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .flex_none()
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        .child(title_zone(theme, state))
        .child(controls(theme, state, cx))
        .child(hint(theme, format!("v{}", state.version)))
}

/// The document title, or the error explaining why there isn't one. Flexible
/// and truncating, so it soaks up leftover width.
pub fn title_zone(theme: &Theme, state: &ToolbarState<'_>) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .overflow_x_hidden()
        .child(match state.error {
            Some(error) => div().text_color(theme.error).child(error.to_string()),
            None => div().child(state.title.to_string()),
        })
}

/// The interactive controls, shared by the standalone toolbar and the
/// merged titlebar.
pub fn controls(
    theme: &Theme,
    state: &ToolbarState<'_>,
    cx: &mut Context<PdfViewer>,
) -> impl IntoElement {
    let highlighting = state.tool == Tool::Highlighter;
    let tool_group = div()
        .flex()
        .flex_row()
        .gap_1()
        .child(button(
            theme,
            "Select".into(),
            state.tool == Tool::Select,
            cx,
            |viewer, _window, cx| viewer.set_tool(Tool::Select, cx),
        ))
        .child(button(
            theme,
            "Highlighter".into(),
            highlighting,
            cx,
            move |viewer, _window, cx| {
                viewer.set_tool(
                    if highlighting {
                        Tool::Select
                    } else {
                        Tool::Highlighter
                    },
                    cx,
                )
            },
        ));

    let swatches = div()
        .flex()
        .flex_row()
        .gap_1()
        .children(theme::highlight_colors().iter().map(|color| {
            swatch(theme, *color, state.highlight_color == *color, cx)
        }));

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_none()
        // Tools + swatches.
        .child(tool_group)
        .child(swatches)
        // Position and zoom.
        .child(hint(
            theme,
            match state.page {
                Some((current, total)) => format!("{current} / {total}"),
                None => "- / -".to_string(),
            },
        ))
        .child(badge(theme, format!("{:.0}%", state.zoom * 100.0)))
        // An update is offered: one click installs and restarts.
        .when_some(state.update_available, |this, version| {
            this.child(button(
                theme,
                format!("Update v{version}").into(),
                true,
                cx,
                |viewer, _window, cx| viewer.install_update(cx),
            ))
        })
        // Update status, if any.
        .when_some(state.update_status, |this, status| {
            this.child(hint(theme, status.to_string()))
        })
        // Export/save feedback, if any. Keep it short so it cannot crowd
        // the window controls off the right edge.
        .when_some(state.status, |this, status| {
            this.child(status_hint(theme, status.to_string()))
        })
        // Pane and window controls.
        .child(button(
            theme,
            "Notes".into(),
            state.notes_open,
            cx,
            |viewer, window, cx| viewer.toggle_notes_pane(window, cx),
        ))
        .child(button(
            theme,
            "Present".into(),
            false,
            cx,
            |viewer, _window, cx| viewer.open_presentation(cx),
        ))
        // Notes + highlights as a standalone markdown file.
        .child(button(
            theme,
            "Export".into(),
            false,
            cx,
            |viewer, _window, cx| viewer.export_review(cx),
        ))
}

/// A clickable text button: flat and muted at rest, a low-alpha hover wash,
/// and color only for state (active tool or call to action).
fn button(
    theme: &Theme,
    label: SharedString,
    active: bool,
    cx: &mut Context<PdfViewer>,
    on_click: impl Fn(&mut PdfViewer, &mut Window, &mut Context<PdfViewer>) + 'static,
) -> gpui::AnyElement {
    let listener = cx.listener(
        move |viewer: &mut PdfViewer,
              _: &MouseUpEvent,
              window: &mut Window,
              cx: &mut Context<PdfViewer>| on_click(viewer, window, cx),
    );
    let hover_bg = if active {
        theme::translucent(theme.accent, 0.24)
    } else {
        gpui::Hsla::from(theme.element_hover)
    };
    let hover_fg = if active { theme.accent } else { theme.text };
    div()
        .flex_none()
        .h(px(24.))
        .px(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .map(|this| {
            if active {
                this.bg(theme::translucent(theme.accent, 0.16))
                    .text_color(theme.accent)
            } else {
                this.text_color(theme.text_muted)
            }
        })
        .hover(move |this| this.bg(hover_bg).text_color(hover_fg).cursor_pointer())
        .on_mouse_up(MouseButton::Left, listener)
        .child(label)
        .into_any_element()
}

/// A highlighter color swatch: a small dot, ringed in accent when selected.
fn swatch(
    theme: &Theme,
    color: Rgba,
    selected: bool,
    cx: &mut Context<PdfViewer>,
) -> gpui::AnyElement {
    let listener = cx.listener(
        move |viewer: &mut PdfViewer, _: &MouseUpEvent, _window: &mut Window, cx: &mut Context<PdfViewer>| {
            viewer.set_highlight_color(color, cx);
        },
    );
    let ring = if selected { theme.accent } else { theme.border };
    div()
        .flex_none()
        .size_3p5()
        .rounded_full()
        .bg(theme::translucent(color, 0.95))
        .map(|this| {
            if selected {
                this.border_2().border_color(ring)
            } else {
                this.border_1().border_color(ring)
            }
        })
        .hover(move |this| this.border_color(theme.accent).cursor_pointer())
        .on_mouse_up(MouseButton::Left, listener)
        .into_any_element()
}

/// A quiet readout (page position, key hint). Secondary chrome stays muted;
/// color is reserved for state and calls to action.
fn hint(theme: &Theme, text: String) -> impl IntoElement {
    div().flex_none().text_color(theme.text_muted).child(text)
}

/// A transient status message with a hard width cap, so a long path or
/// error cannot push the toolbar controls out of the window.
fn status_hint(theme: &Theme, text: String) -> impl IntoElement {
    div()
        .flex_none()
        .max_w(px(200.))
        .overflow_x_hidden()
        .text_color(theme.text_muted)
        .child(text)
}

/// A readout with a little more weight than a hint (the zoom level).
fn badge(theme: &Theme, text: String) -> impl IntoElement {
    div().flex_none().text_color(theme.text).child(text)
}
