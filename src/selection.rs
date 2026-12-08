//! Text selection over a page's glyph boxes.
//!
//! Pdfium exposes every glyph with a box in page fractions. Selection is
//! stored as an anchor and focus point; the glyph range and painted quads are
//! derived on demand. This keeps the model tiny (two points), makes selection
//! survive zoom and resize for free, and leaves all the geometry in pure,
//! testable functions.

use crate::pdf::document::CharBox;

/// How close (in page fractions) a point must be to a glyph for a selection
/// endpoint to snap to the text layer.
pub const SNAP_RADIUS: f32 = 0.03;

/// Minimum pointer travel (in page fractions) for a press to count as a
/// selection drag rather than a click.
pub const MIN_DRAG: f32 = 0.002;

/// True when the pointer moved between press and release. Clicks clear the
/// selection instead of selecting a single glyph.
pub fn is_drag(anchor: (f32, f32), focus: (f32, f32)) -> bool {
    (anchor.0 - focus.0).abs() > MIN_DRAG || (anchor.1 - focus.1).abs() > MIN_DRAG
}

/// A quad in page fractions: `(x0, y0, x1, y1)`.
pub type Quad = (f32, f32, f32, f32);

/// An in-progress or finished selection on one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub page: usize,
    /// Where the drag began.
    pub anchor: (f32, f32),
    /// Where the pointer is now.
    pub focus: (f32, f32),
}

impl Selection {
    /// Creates a selection with both endpoints at `point`.
    pub fn new(page: usize, point: (f32, f32)) -> Self {
        Self {
            page,
            anchor: point,
            focus: point,
        }
    }

    /// The selected glyph-index range, normalized so `from <= to`. `None`
    /// when neither endpoint is close enough to the text layer.
    pub fn glyph_range(&self, glyphs: &[CharBox]) -> Option<(usize, usize)> {
        glyph_range(glyphs, self.anchor, self.focus, SNAP_RADIUS)
    }
}

/// Distance from a point to a glyph box, in page fractions.
pub fn box_distance(point: (f32, f32), glyph: &CharBox) -> f32 {
    let dx = (glyph.x0 - point.0).max(0.0).max(point.0 - glyph.x1);
    let dy = (glyph.y0 - point.1).max(0.0).max(point.1 - glyph.y1);
    (dx * dx + dy * dy).sqrt()
}

/// The glyph nearest to `point`, with its distance.
pub fn nearest_glyph(glyphs: &[CharBox], point: (f32, f32)) -> Option<(usize, f32)> {
    glyphs
        .iter()
        .enumerate()
        .map(|(index, glyph)| (index, box_distance(point, glyph)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// True when `point` is close enough to any glyph to be considered on text.
pub fn hits_text(glyphs: &[CharBox], point: (f32, f32)) -> bool {
    glyphs
        .iter()
        .any(|glyph| box_distance(point, glyph) <= SNAP_RADIUS)
}

/// The glyph-index range between two drag endpoints.
///
/// Glyphs are stored in reading order, so the range is exactly the text
/// between the endpoints. `None` when the page has no text layer or both
/// endpoints are farther than `radius` from any glyph (a free drag).
pub fn glyph_range(
    glyphs: &[CharBox],
    start: (f32, f32),
    end: (f32, f32),
    radius: f32,
) -> Option<(usize, usize)> {
    let (first, first_distance) = nearest_glyph(glyphs, start)?;
    let (last, last_distance) = nearest_glyph(glyphs, end)?;
    if first_distance > radius && last_distance > radius {
        return None;
    }
    Some((first.min(last), first.max(last)))
}

/// Merges a glyph range into one quad per text line, with a small bleed so
/// the result reads like a marker pen rather than a tight box.
pub fn line_quads(glyphs: &[CharBox], from: usize, to: usize, pad: f32) -> Vec<Quad> {
    let Some(selection) = glyphs.get(from..=to) else {
        return Vec::new();
    };

    let mut lines: Vec<Quad> = Vec::new();
    for glyph in selection {
        if let Some(line) = lines.last_mut() {
            let overlap = line.3.min(glyph.y1) - line.1.max(glyph.y0);
            let min_height = (line.3 - line.1).min(glyph.y1 - glyph.y0);
            // Same visual line: vertically overlapping and not jumping back
            // to the left margin.
            if overlap > min_height * 0.5 && glyph.x0 >= line.0 - 0.05 {
                line.0 = line.0.min(glyph.x0);
                line.1 = line.1.min(glyph.y0);
                line.2 = line.2.max(glyph.x1);
                line.3 = line.3.max(glyph.y1);
                continue;
            }
        }
        lines.push((glyph.x0, glyph.y0, glyph.x1, glyph.y1));
    }

    lines
        .into_iter()
        .map(|(x0, y0, x1, y1)| {
            (
                x0 - pad,
                y0 + pad * 0.5,
                x1 + pad,
                (y1 - pad * 0.5).max(y0 + pad * 0.5),
            )
        })
        .collect()
}

/// Reconstructs the text covered by a glyph range.
///
/// PDF text extraction gives glyphs in reading order but not the original
/// whitespace layout, so line breaks and word gaps are inferred from
/// geometry. This is what `Ctrl+C` puts on the clipboard.
pub fn selected_text(glyphs: &[CharBox], from: usize, to: usize) -> String {
    let Some(selection) = glyphs.get(from..=to) else {
        return String::new();
    };

    let mut text = String::new();
    let mut previous: Option<&CharBox> = None;
    for glyph in selection {
        if let Some(previous) = previous {
            let height = (previous.y1 - previous.y0)
                .min(glyph.y1 - glyph.y0)
                .max(f32::EPSILON);
            let overlap = previous.y1.min(glyph.y1) - previous.y0.max(glyph.y0);
            if overlap < height * 0.4 {
                // A new line. Avoid piling up blank lines if the text layer
                // emits several glyphs for a single break.
                if !text.ends_with('\n') {
                    text.push('\n');
                }
            } else {
                let gap = glyph.x0 - previous.x1;
                let width = (glyph.x1 - glyph.x0)
                    .max(previous.x1 - previous.x0)
                    .max(f32::EPSILON);
                let last_is_space = text.chars().next_back().is_some_and(char::is_whitespace);
                if gap > width * 0.35 && !last_is_space && !glyph.ch.is_whitespace() {
                    text.push(' ');
                }
            }
        }
        text.push(glyph.ch);
        previous = Some(glyph);
    }

    // Trim trailing whitespace on each line, then the whole result.
    text.split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(x0: f32, y0: f32, x1: f32, y1: f32, ch: char) -> CharBox {
        CharBox { x0, y0, x1, y1, ch }
    }

    /// Two lines of text, roughly: "Hi there" / "world".
    fn sample() -> Vec<CharBox> {
        vec![
            glyph(0.10, 0.10, 0.12, 0.14, 'H'),
            glyph(0.12, 0.10, 0.14, 0.14, 'i'),
            glyph(0.20, 0.10, 0.22, 0.14, 't'),
            glyph(0.22, 0.10, 0.24, 0.14, 'h'),
            glyph(0.24, 0.10, 0.26, 0.14, 'e'),
            glyph(0.26, 0.10, 0.28, 0.14, 'r'),
            glyph(0.28, 0.10, 0.30, 0.14, 'e'),
            glyph(0.10, 0.20, 0.13, 0.24, 'w'),
            glyph(0.13, 0.20, 0.16, 0.24, 'o'),
            glyph(0.16, 0.20, 0.19, 0.24, 'r'),
            glyph(0.19, 0.20, 0.22, 0.24, 'l'),
            glyph(0.22, 0.20, 0.25, 0.24, 'd'),
        ]
    }

    #[test]
    fn distance_is_zero_inside_a_glyph() {
        let glyph = glyph(0.1, 0.1, 0.2, 0.2, 'x');
        assert_eq!(box_distance((0.15, 0.15), &glyph), 0.0);
    }

    #[test]
    fn nearest_glyph_picks_the_closest_box() {
        let glyphs = sample();
        let (index, distance) = nearest_glyph(&glyphs, (0.11, 0.12)).unwrap();
        assert_eq!(index, 0);
        assert_eq!(distance, 0.0);
    }

    #[test]
    fn range_normalizes_a_reversed_drag() {
        let glyphs = sample();
        let forward = glyph_range(&glyphs, (0.11, 0.12), (0.24, 0.22), SNAP_RADIUS);
        let backward = glyph_range(&glyphs, (0.24, 0.22), (0.11, 0.12), SNAP_RADIUS);
        assert_eq!(forward, backward);
        assert_eq!(forward, Some((0, 11)));
    }

    #[test]
    fn range_rejects_drags_far_from_text() {
        let glyphs = sample();
        assert_eq!(
            glyph_range(&glyphs, (0.9, 0.9), (0.8, 0.8), SNAP_RADIUS),
            None
        );
    }

    #[test]
    fn one_endpoint_near_text_is_enough_to_snap() {
        let glyphs = sample();
        assert!(glyph_range(&glyphs, (0.11, 0.12), (0.9, 0.9), SNAP_RADIUS).is_some());
    }

    #[test]
    fn line_quads_splits_lines_and_pads() {
        let glyphs = sample();
        let quads = line_quads(&glyphs, 0, 11, 0.004);
        assert_eq!(quads.len(), 2, "one quad per text line");
        assert!(quads[0].0 < 0.10, "left edge is padded");
        assert!(quads[0].2 > 0.30, "right edge is padded");
        assert!(quads[1].1 > quads[0].1, "second line sits lower");
    }

    #[test]
    fn line_quads_tolerates_out_of_bounds_ranges() {
        let glyphs = sample();
        assert!(line_quads(&glyphs, 0, 999, 0.004).is_empty());
        assert!(line_quads(&glyphs, 5, 2, 0.004).is_empty());
    }

    #[test]
    fn selected_text_rebuilds_words_and_lines() {
        let glyphs = sample();
        // "Hi" + gap + "there", then a new line "world".
        assert_eq!(selected_text(&glyphs, 0, 11), "Hi there\nworld");
    }

    #[test]
    fn selected_text_trims_trailing_space() {
        let glyphs = vec![
            glyph(0.0, 0.0, 0.1, 0.1, 'a'),
            glyph(0.1, 0.0, 0.2, 0.1, ' '),
        ];
        assert_eq!(selected_text(&glyphs, 0, 1), "a");
    }

    #[test]
    fn selected_text_handles_empty_input() {
        assert_eq!(selected_text(&[], 0, 0), "");
    }

    #[test]
    fn tiny_pointer_movement_is_a_click_not_a_drag() {
        assert!(!is_drag((0.10, 0.10), (0.10, 0.10)));
        assert!(!is_drag((0.10, 0.10), (0.101, 0.101)));
        assert!(is_drag((0.10, 0.10), (0.12, 0.10)));
        assert!(is_drag((0.10, 0.10), (0.10, 0.13)));
    }

    #[test]
    fn hits_text_uses_the_snap_radius() {
        let glyphs = sample();
        assert!(hits_text(&glyphs, (0.11, 0.12)));
        assert!(!hits_text(&glyphs, (0.9, 0.9)));
    }
}
