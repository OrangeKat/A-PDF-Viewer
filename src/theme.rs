//! Colors and shared styling knobs. Restyle the app here.

use gpui::{Rgba, rgb};

/// The viewer palette.
///
/// Intentionally a plain struct: everything reads from one instance so a
/// future settings system (light/dark, user themes) only has to change what
/// `Theme::dark()` returns, not every call site.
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
}

impl Theme {
    /// The default dark palette.
    pub fn dark() -> Self {
        Self {
            background: rgb(0x101014),
            surface: rgb(0x1c1c22),
            border: rgb(0x32323c),
            text: rgb(0xe8e8ec),
            text_muted: rgb(0x90909c),
            error: rgb(0xf07178),
            accent: rgb(0x7aa2f7),
            page_placeholder: rgb(0x2a2a33),
        }
    }
}

/// Highlighter swatches, in toolbar display order.
pub fn highlight_colors() -> [Rgba; 5] {
    [
        rgb(0xffd60a), // yellow
        rgb(0x70e085), // green
        rgb(0x5cc5ff), // blue
        rgb(0xff8fab), // pink
        rgb(0xffa94d), // orange
    ]
}

/// Opacity used when painting highlight quads over a page.
pub const HIGHLIGHT_ALPHA: f32 = 0.35;

/// An [`Rgba`] with its alpha scaled — `Rgba` has no `opacity` of its own,
/// so all translucent UI colors go through here.
pub fn translucent(color: Rgba, alpha: f32) -> gpui::Hsla {
    gpui::Hsla::from(color).opacity(alpha)
}
