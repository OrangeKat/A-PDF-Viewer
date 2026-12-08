//! Catppuccin Mocha palette and shared visual constants.
//!
//! Every color in the app comes from [`Theme`]. A future settings system can
//! introduce more themes by adding constructors here and choosing one at
//! startup; no call site needs to change. The default is Catppuccin Mocha
//! (<https://catppuccin.com>).

use gpui::{Hsla, Rgba, rgb};

/// The viewer palette.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Window background behind the pages (Catppuccin `base`).
    pub background: Rgba,
    /// Raised surfaces: titlebar, toolbar, notes pane (`mantle`).
    pub surface: Rgba,
    /// Hairline borders and separators (`surface0`).
    pub border: Rgba,
    /// Primary text (`text`).
    pub text: Rgba,
    /// Secondary text: hints and muted labels (`subtext0`).
    pub text_muted: Rgba,
    /// Errors such as a failed file open or page render (`red`).
    pub error: Rgba,
    /// Accents, active tools, selections (`blue`).
    pub accent: Rgba,
    /// Off-screen pages waiting to rasterize (`surface0`).
    pub page_placeholder: Rgba,
    /// Hover wash for interactive elements (`surface0`).
    pub element_hover: Rgba,
}

impl Theme {
    /// The Catppuccin Mocha palette.
    pub fn dark() -> Self {
        Self {
            background: rgb(0x1e1e2e),       // base
            surface: rgb(0x181825),          // mantle
            border: rgb(0x313244),           // surface0
            text: rgb(0xcdd6f4),             // text
            text_muted: rgb(0xa6adc8),       // subtext0
            error: rgb(0xf38ba8),            // red
            accent: rgb(0x89b4fa),           // blue
            page_placeholder: rgb(0x313244), // surface0
            element_hover: rgb(0x313244),    // surface0
        }
    }
}

/// Highlighter swatches, in toolbar display order. The hues are Catppuccin
/// Mocha's yellow, green, blue, pink, and peach.
pub fn highlight_colors() -> [Rgba; 5] {
    [
        rgb(0xf9e2af), // yellow
        rgb(0xa6e3a1), // green
        rgb(0x89b4fa), // blue
        rgb(0xf5c2e7), // pink
        rgb(0xfab387), // peach
    ]
}

/// Opacity used when painting committed highlight quads over a page.
pub const HIGHLIGHT_ALPHA: f32 = 0.35;

/// Opacity used when painting a text selection over a page. Selections sit
/// above highlights, so they need enough tint to stay visible on top of one.
pub const SELECTION_ALPHA: f32 = 0.32;

/// Scales a color's alpha. `Rgba` has no opacity modifier of its own, so all
/// translucent UI colors go through this helper.
pub fn translucent(color: Rgba, alpha: f32) -> Hsla {
    Hsla::from(color).opacity(alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_is_catppuccin_mocha() {
        let theme = Theme::dark();
        assert_eq!(theme.background, rgb(0x1e1e2e));
        assert_eq!(theme.surface, rgb(0x181825));
        assert_eq!(theme.text, rgb(0xcdd6f4));
        assert_eq!(theme.accent, rgb(0x89b4fa));
        assert_eq!(theme.error, rgb(0xf38ba8));
    }

    #[test]
    fn provides_five_distinct_highlight_colors() {
        let colors = highlight_colors();
        assert_eq!(colors.len(), 5);
        for (index, color) in colors.iter().enumerate() {
            assert!(
                !colors[..index].contains(color),
                "highlight swatches must be distinguishable"
            );
        }
    }

    #[test]
    fn translucent_scales_alpha() {
        let color = rgb(0x89b4fa);
        assert_eq!(translucent(color, 0.0).a, 0.0);
        assert_eq!(translucent(color, 1.0).a, 1.0);
    }
}
