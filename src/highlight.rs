//! Highlight annotations: translucent quads laid over pages.
//!
//! Coordinates are stored as fractions of the page box (0..=1, origin at the
//! top-left) so highlights survive zooming and window resizing. They are kept
//! in app state, not written into the PDF - see the README for the export
//! roadmap.

use gpui::{Bounds, PaintQuad, Pixels, Rgba, fill, point, size};

use crate::theme;

/// A highlight rectangle over page `page`, in page fractions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighlightRect {
    pub page: usize,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub color: Rgba,
    /// All quads laid down by one drag share a group; right-click erases the
    /// whole group. Zero means "standalone" (erased individually).
    pub group: u32,
}

impl HighlightRect {
    /// Creates a highlight, normalizing corner order.
    #[allow(clippy::too_many_arguments)]
    pub fn new(page: usize, x0: f32, y0: f32, x1: f32, y1: f32, color: Rgba) -> Self {
        Self {
            page,
            x0: x0.min(x1),
            y0: y0.min(y1),
            x1: x0.max(x1),
            y1: y0.max(y1),
            color,
            group: 0,
        }
    }

    /// Tags this quad as part of a multi-quad annotation (one drag).
    pub fn with_group(mut self, group: u32) -> Self {
        self.group = group;
        self
    }

    /// True if the page-fraction point `(x, y)` is inside (or near) this
    /// highlight. Used for right-click erasure.
    pub fn contains(&self, x: f32, y: f32, padding: f32) -> bool {
        x >= self.x0 - padding
            && x <= self.x1 + padding
            && y >= self.y0 - padding
            && y <= self.y1 + padding
    }

    /// The highlight's area as a fraction of the page. Used to reject
    /// accidental click-drags that are really just clicks.
    pub fn area(&self) -> f32 {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }

    /// The on-screen quad for this highlight, inside `page_bounds`.
    pub fn quad_in(&self, page_bounds: &Bounds<Pixels>) -> PaintQuad {
        let w = page_bounds.size.width;
        let h = page_bounds.size.height;
        let x = page_bounds.left() + self.x0 * w;
        let y = page_bounds.top() + self.y0 * h;
        let quad = Bounds::new(
            point(x, y),
            size(self.x1 * w - self.x0 * w, self.y1 * h - self.y0 * h),
        );
        fill(quad, crate::theme::translucent(self.color, theme::HIGHLIGHT_ALPHA))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color() -> Rgba {
        crate::theme::highlight_colors()[0]
    }

    #[test]
    fn constructor_normalizes_corner_order() {
        let forward = HighlightRect::new(2, 0.1, 0.2, 0.3, 0.4, color());
        let reversed = HighlightRect::new(2, 0.3, 0.4, 0.1, 0.2, color());
        assert_eq!(forward.x0, reversed.x0);
        assert_eq!(forward.y0, reversed.y0);
        assert_eq!(forward.x1, reversed.x1);
        assert_eq!(forward.y1, reversed.y1);
    }

    #[test]
    fn contains_uses_padding_for_easy_right_clicks() {
        let rect = HighlightRect::new(0, 0.2, 0.2, 0.4, 0.25, color());
        assert!(rect.contains(0.3, 0.22, 0.0));
        assert!(!rect.contains(0.1, 0.22, 0.0));
        assert!(rect.contains(0.19, 0.22, 0.02));
    }

    #[test]
    fn area_is_the_normalized_fraction() {
        let rect = HighlightRect::new(0, 0.1, 0.1, 0.5, 0.3, color());
        assert!((rect.area() - 0.08).abs() < 1e-6);
    }

    #[test]
    fn group_tagging_is_chainable() {
        let rect = HighlightRect::new(0, 0.0, 0.0, 0.1, 0.1, color()).with_group(7);
        assert_eq!(rect.group, 7);
    }
}
