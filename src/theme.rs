//! Colors and shared styling knobs. Restyle the app here.

use gpui::{Rgba, rgb};

/// The viewer palette.
///
/// Intentionally a plain struct: everything reads from one instance so a
/// future settings system (light/dark, user themes) only has to change what
/// `Theme::dark()` returns, not every call site. The default follows Zed's
/// One Dark theme.
// TODO: follow the window appearance (`cx.observe_window_appearance`) or a
// user setting instead of always using the dark palette.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Window background, behind the pages.
    pub background: Rgba,
    /// Raised surfaces: toolbar, page placeholders.
    pub surface: Rgba,
    /// Hairline borders.
    pub border: Rgba,
    /// Primary text.
    pub text: Rgba,
    /// Secondary text: hints, muted labels.
    pub text_muted: Rgba,
    /// Errors (failed file open, failed page render).
    pub error: Rgba,
    /// Accents: page indicator, active zoom.
    pub accent: Rgba,
    /// Off-screen pages waiting to rasterize.
    pub page_placeholder: Rgba,
    /// Hover background for interactive elements (Zed's element.hover).
    pub element_hover: Rgba,
}

impl Theme {
    /// Zed's One Dark palette.
    pub fn dark() -> Self {
        Self {
            background: rgb(0x282c34), // editor background
            surface: rgb(0x21252b),    // title bar, toolbar, panels
            border: rgb(0x3b4048),
            text: rgb(0xabb2bf),
            text_muted: rgb(0x5c6370),
            error: rgb(0xe06c75),
            accent: rgb(0x61afef),
            page_placeholder: rgb(0x2c313a),
            element_hover: rgb(0x3e4451),
        }
    }
}

/// Highlighter swatches, in toolbar display order.
pub fn highlight_colors() -> [Rgba; 5] {
    [
        rgb(0xe5c07b), // yellow
        rgb(0x98c379), // green
        rgb(0x61afef), // blue
        rgb(0xe06c75), // red
        rgb(0xc678dd), // purple
    ]
}

/// Opacity used when painting highlight quads over a page.
pub const HIGHLIGHT_ALPHA: f32 = 0.35;

/// An [`Rgba`] with its alpha scaled - `Rgba` has no `opacity` of its own,
/// so all translucent UI colors go through here.
pub fn translucent(color: Rgba, alpha: f32) -> gpui::Hsla {
    gpui::Hsla::from(color).opacity(alpha)
}
