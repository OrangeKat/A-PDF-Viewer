//! Custom scrollbar geometry.
//!
//! gpui paints no scrollbars of its own, so the viewer draws a slim thumb
//! over the page column. The thumb has a minimum height (it stays grabbable
//! in long documents) and is clamped to the track. Keeping the math here
//! makes it pure and easy to regression-test.

/// Vertical extent of the scrollbar thumb, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    /// Distance from the top of the track.
    pub top: f32,
    /// Thumb height.
    pub height: f32,
}

/// Computes the thumb for a viewport/track `viewport` pixels tall with
/// `max_offset` pixels of scrollable content and `scrolled` pixels already
/// scrolled. Returns `None` when there is nothing to scroll.
pub fn thumb(viewport: f32, max_offset: f32, scrolled: f32, min_height: f32) -> Option<Thumb> {
    if viewport <= 0.0 || max_offset <= 0.0 {
        return None;
    }

    let content = viewport + max_offset;
    let height = (viewport * viewport / content)
        .max(min_height)
        .min(viewport);
    let top = (scrolled * viewport / content)
        .max(0.0)
        .min(viewport - height);
    Some(Thumb { top, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_thumb_when_everything_fits() {
        assert_eq!(thumb(600.0, 0.0, 0.0, 24.0), None);
        assert_eq!(thumb(0.0, 100.0, 0.0, 24.0), None);
    }

    #[test]
    fn thumb_never_shorter_than_the_minimum() {
        let thumb = thumb(600.0, 1_000_000.0, 0.0, 24.0).unwrap();
        assert_eq!(thumb.height, 24.0);
        assert_eq!(thumb.top, 0.0);
    }

    #[test]
    fn thumb_shrinks_with_content_but_stays_proportional() {
        let small = thumb(600.0, 600.0, 0.0, 24.0).unwrap();
        let large = thumb(600.0, 5_400.0, 0.0, 24.0).unwrap();
        assert!(large.height < small.height);
        assert!(large.height >= 24.0);
    }

    #[test]
    fn thumb_stays_inside_the_track() {
        let thumb = thumb(600.0, 5_400.0, 5_400.0, 24.0).unwrap();
        assert!(thumb.top >= 0.0);
        assert!(thumb.top + thumb.height <= 600.0 + f32::EPSILON);
    }

    #[test]
    fn scrolling_moves_the_thumb_down() {
        let top_thumb = thumb(600.0, 5_400.0, 0.0, 24.0).unwrap();
        let middle = thumb(600.0, 5_400.0, 2_700.0, 24.0).unwrap();
        assert!(middle.top > top_thumb.top);
    }
}
