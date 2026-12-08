//! Persisted highlights and the review export.
//!
//! Highlights are app-level annotations, so they are stored beside the PDF
//! rather than rewritten into it:
//!
//! - `<file>.apv.json` holds the highlight geometry, colors, and groups.
//! - `<file>.notes.md` holds the markdown notes (managed by `notes.rs`).
//!
//! Both files travel with the PDF, so moving the PDF and its sidecars keeps
//! the work together without touching the original document.
//!
//! The review export renders a standalone markdown file for a collaborator:
//! the notes verbatim, then every highlight grouped by page and color with
//! the text it covers reconstructed from the glyph layer.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use gpui::{Rgba, rgb};
use serde::{Deserialize, Serialize};

use crate::{
    highlight::HighlightRect,
    pdf::document::{CharBox, Document},
    selection, theme,
};

/// Marker written into the JSON sidecar so future formats are detectable.
const FORMAT: &str = "apv-annotations";
/// Current sidecar schema version.
const VERSION: u32 = 1;

/// Path of the highlight sidecar for `pdf`: `<file>.apv.json`.
pub fn sidecar_path(pdf: &Path) -> PathBuf {
    with_suffix(pdf, ".apv.json")
}

/// Suggested standalone review filename for `pdf`: `<file>.review.md`.
pub fn review_file_name(pdf: &Path) -> String {
    let mut name = pdf.file_name().unwrap_or_default().to_os_string();
    name.push(".review.md");
    name.to_string_lossy().into_owned()
}

/// Default review path next to `pdf`, used when no save dialog is available.
pub fn default_review_path(pdf: &Path) -> PathBuf {
    with_suffix(pdf, ".review.md")
}

/// Where an unreadable sidecar is parked before starting fresh.
pub fn backup_path(sidecar: &Path) -> PathBuf {
    let mut name = sidecar.as_os_str().to_os_string();
    name.push(".bak");
    PathBuf::from(name)
}

fn with_suffix(pdf: &Path, suffix: &str) -> PathBuf {
    let mut name = pdf.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    pdf.with_file_name(name)
}

/// Metadata stored alongside highlights so a sidecar can be matched to its
/// document (and diagnosed later if it does not line up).
#[derive(Debug, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub file_name: String,
    pub page_count: usize,
    pub size_bytes: Option<u64>,
}

/// One persisted highlight rectangle.
#[derive(Debug, Serialize, Deserialize)]
pub struct SavedHighlight {
    pub page: usize,
    /// `[x0, y0, x1, y1]` in page fractions.
    pub rect: [f32; 4],
    /// Palette index when the color is one of the standard swatches.
    #[serde(default)]
    pub swatch: Option<usize>,
    /// Hex fallback for custom colors.
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub group: u32,
}

/// The JSON document written to `<file>.apv.json`.
#[derive(Debug, Serialize, Deserialize)]
pub struct AnnotationsFile {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub document: Option<DocumentInfo>,
    #[serde(default)]
    pub highlights: Vec<SavedHighlight>,
}

/// Writes the current highlights beside the PDF, atomically.
pub fn save(path: &Path, document: &Document, highlights: &[HighlightRect]) -> Result<()> {
    let document_info = DocumentInfo {
        file_name: document.file_name().to_string(),
        page_count: document.page_count(),
        size_bytes: fs::metadata(document.path()).ok().map(|meta| meta.len()),
    };
    let file = AnnotationsFile {
        format: FORMAT.to_string(),
        version: VERSION,
        document: Some(document_info),
        highlights: highlights.iter().map(SavedHighlight::from).collect(),
    };
    let bytes = serde_json::to_vec_pretty(&file).context("failed to serialize highlights")?;
    write_atomic(path, &bytes)
}

/// Loads highlights from a sidecar. A missing file yields an empty list;
/// malformed or newer files are reported as errors so the caller can avoid
/// overwriting them.
pub fn load(path: &Path) -> Result<Vec<HighlightRect>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", path.display()));
        }
    };
    let file: AnnotationsFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    if file.format != FORMAT {
        bail!("{} is not an APV annotation file", path.display());
    }
    if file.version > VERSION {
        bail!(
            "{} was written by a newer APV version (schema {})",
            path.display(),
            file.version
        );
    }
    Ok(file
        .highlights
        .iter()
        .filter_map(SavedHighlight::to_rect)
        .collect())
}

impl From<&HighlightRect> for SavedHighlight {
    fn from(highlight: &HighlightRect) -> Self {
        let swatch = theme::highlight_colors()
            .iter()
            .position(|color| *color == highlight.color);
        Self {
            page: highlight.page,
            rect: [highlight.x0, highlight.y0, highlight.x1, highlight.y1],
            swatch,
            color: color_hex(highlight.color),
            group: highlight.group,
        }
    }
}

impl SavedHighlight {
    /// Rebuilds a highlight, rejecting malformed coordinates or colors.
    fn to_rect(&self) -> Option<HighlightRect> {
        if self.rect.iter().any(|value| !value.is_finite()) {
            return None;
        }
        let color = self
            .swatch
            .and_then(|index| theme::highlight_colors().get(index).copied())
            .or_else(|| parse_hex(&self.color))?;
        let clamp = |value: f32| value.clamp(0.0, 1.0);
        let [x0, y0, x1, y1] = self.rect;
        Some(
            HighlightRect::new(
                self.page,
                clamp(x0),
                clamp(y0),
                clamp(x1),
                clamp(y1),
                color,
            )
            .with_group(self.group),
        )
    }
}

/// One annotation ready to render into the review: a page, a color, and the
/// text the quads cover (reconstructed from the glyph layer, if any).
#[derive(Clone, Debug)]
pub struct ReviewAnnotation {
    pub page: usize,
    pub color: Rgba,
    pub text: String,
}

/// Collects and groups the highlights, attaching the covered text.
pub fn collect_review(document: &Document, highlights: &[HighlightRect]) -> Vec<ReviewAnnotation> {
    group_annotations(highlights)
        .into_iter()
        .map(|annotation| {
            let glyphs = document.page_char_boxes(annotation.page);
            ReviewAnnotation {
                page: annotation.page,
                color: annotation.color,
                text: annotation_text(&glyphs, &annotation.rects),
            }
        })
        .collect()
}

/// A group of quads that belong to one user action.
struct Annotation {
    page: usize,
    group: u32,
    color: Rgba,
    rects: Vec<HighlightRect>,
}

impl Annotation {
    fn top(&self) -> f32 {
        self.rects
            .iter()
            .map(|rect| rect.y0)
            .fold(f32::INFINITY, f32::min)
    }

    fn left(&self) -> f32 {
        self.rects
            .iter()
            .map(|rect| rect.x0)
            .fold(f32::INFINITY, f32::min)
    }
}

/// Merges quads by `(page, group)`, keeping standalone highlights (`group`
/// 0) individual, and sorts them into reading order.
fn group_annotations(highlights: &[HighlightRect]) -> Vec<Annotation> {
    let mut annotations: Vec<Annotation> = Vec::new();
    for highlight in highlights {
        if highlight.group != 0 {
            if let Some(existing) = annotations
                .iter_mut()
                .find(|a| a.page == highlight.page && a.group == highlight.group)
            {
                existing.rects.push(*highlight);
                continue;
            }
        }
        annotations.push(Annotation {
            page: highlight.page,
            group: highlight.group,
            color: highlight.color,
            rects: vec![*highlight],
        });
    }
    annotations.sort_by(|a, b| {
        a.page
            .cmp(&b.page)
            .then_with(|| a.top().total_cmp(&b.top()))
            .then_with(|| a.left().total_cmp(&b.left()))
    });
    annotations
}

/// Text covered by a set of quads: glyph centers inside any quad define the
/// selected range in reading order.
fn annotation_text(glyphs: &[CharBox], rects: &[HighlightRect]) -> String {
    let mut first = None;
    let mut last = None;
    for (index, glyph) in glyphs.iter().enumerate() {
        let x = (glyph.x0 + glyph.x1) / 2.0;
        let y = (glyph.y0 + glyph.y1) / 2.0;
        let covered = rects
            .iter()
            .any(|rect| x >= rect.x0 && x <= rect.x1 && y >= rect.y0 && y <= rect.y1);
        if covered {
            first.get_or_insert(index);
            last = Some(index);
        }
    }
    match (first, last) {
        (Some(first), Some(last)) => selection::selected_text(glyphs, first, last),
        _ => String::new(),
    }
}

/// Renders the standalone markdown review.
pub fn review_markdown(
    file_name: &str,
    page_count: usize,
    notes: &str,
    annotations: &[ReviewAnnotation],
    version: &str,
) -> String {
    let page_word = if page_count == 1 { "page" } else { "pages" };
    let mut out = String::new();
    out.push_str(&format!("# APV review: {file_name}\n\n"));
    out.push_str(&format!("- Document: `{file_name}` ({page_count} {page_word})\n"));
    out.push_str(&format!("- Generated by APV v{version}\n"));
    out.push_str(&format!("- Highlights: {}\n\n", annotations.len()));

    out.push_str("## Notes\n\n");
    let notes = notes.trim();
    if notes.is_empty() {
        out.push_str("_No notes._\n\n");
    } else {
        out.push_str(notes);
        out.push_str("\n\n");
    }

    out.push_str("## Highlights\n\n");
    if annotations.is_empty() {
        out.push_str("_No highlights._\n");
        return out;
    }

    let mut current_page = None;
    for annotation in annotations {
        if current_page != Some(annotation.page) {
            current_page = Some(annotation.page);
            out.push_str(&format!("### Page {}\n\n", annotation.page + 1));
        }
        out.push_str(&format!("**{} highlight**\n\n", color_name(annotation.color)));
        let text = annotation.text.trim();
        if text.is_empty() {
            out.push_str("_Area highlight (no text layer)._\n\n");
        } else {
            for line in text.lines() {
                out.push_str(&format!("> {line}\n"));
            }
            out.push('\n');
        }
    }
    out
}

/// Human name for a swatch color; custom colors fall back to hex.
pub fn color_name(color: Rgba) -> String {
    const NAMES: [&str; 5] = ["Yellow", "Green", "Blue", "Pink", "Peach"];
    match theme::highlight_colors()
        .iter()
        .position(|candidate| *candidate == color)
    {
        Some(index) => NAMES[index].to_string(),
        None => color_hex(color),
    }
}

/// `#rrggbb` for a color.
pub fn color_hex(color: Rgba) -> String {
    fn channel(value: f32) -> u8 {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    }
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.r),
        channel(color.g),
        channel(color.b)
    )
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

/// Writes through a temp file so a crash cannot leave a half-written sidecar.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp_name = path.as_os_str().to_os_string();
    temp_name.push(".tmp");
    let temp = PathBuf::from(temp_name);

    fs::write(&temp, bytes).with_context(|| format!("failed to write {}", temp.display()))?;
    if fs::rename(&temp, path).is_err() {
        // Windows refuses to replace in some cases; removing first is safe
        // because the temp file already holds the complete contents.
        let _ = fs::remove_file(path);
        fs::rename(&temp, path)
            .with_context(|| format!("failed to replace {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::document::CharBox;

    fn glyph(x0: f32, x1: f32, y0: f32, y1: f32, ch: char) -> CharBox {
        CharBox {
            x0,
            y0,
            x1,
            y1,
            ch,
        }
    }

    /// Two lines: "ab" then "cd".
    fn glyphs() -> Vec<CharBox> {
        vec![
            glyph(0.10, 0.12, 0.10, 0.14, 'a'),
            glyph(0.12, 0.14, 0.10, 0.14, 'b'),
            glyph(0.10, 0.12, 0.20, 0.24, 'c'),
            glyph(0.12, 0.14, 0.20, 0.24, 'd'),
        ]
    }

    fn highlight(x0: f32, y0: f32, x1: f32, y1: f32, group: u32) -> HighlightRect {
        HighlightRect::new(
            0,
            x0,
            y0,
            x1,
            y1,
            theme::highlight_colors()[0],
        )
        .with_group(group)
    }

    #[test]
    fn sidecar_paths_stay_beside_the_pdf() {
        let pdf = Path::new("/tmp/book.pdf");
        assert_eq!(sidecar_path(pdf), Path::new("/tmp/book.pdf.apv.json"));
        assert_eq!(
            default_review_path(pdf),
            Path::new("/tmp/book.pdf.review.md")
        );
        assert_eq!(review_file_name(pdf), "book.pdf.review.md");
        assert_eq!(
            backup_path(&sidecar_path(pdf)),
            Path::new("/tmp/book.pdf.apv.json.bak")
        );
    }

    #[test]
    fn saved_highlight_round_trips() {
        let original = HighlightRect::new(
            3,
            0.1,
            0.2,
            0.3,
            0.4,
            theme::highlight_colors()[2],
        )
        .with_group(9);
        let saved = SavedHighlight::from(&original);
        assert_eq!(saved.swatch, Some(2));
        let restored = saved.to_rect().unwrap();
        assert_eq!(restored.page, 3);
        assert_eq!(restored.group, 9);
        assert_eq!(restored.color, original.color);
        assert!((restored.x0 - 0.1).abs() < 1e-6);
        assert!((restored.y1 - 0.4).abs() < 1e-6);
    }

    #[test]
    fn saved_coordinates_are_clamped_and_colors_fall_back_to_hex() {
        let saved = SavedHighlight {
            page: 0,
            rect: [-1.0, -0.5, 2.0, 1.5],
            swatch: None,
            color: "#89b4fa".into(),
            group: 0,
        };
        let restored = saved.to_rect().unwrap();
        assert_eq!((restored.x0, restored.y0, restored.x1, restored.y1), (0.0, 0.0, 1.0, 1.0));
        assert_eq!(restored.color, theme::highlight_colors()[2]);
    }

    #[test]
    fn hex_colors_round_trip() {
        for color in theme::highlight_colors() {
            let hex = color_hex(color);
            assert_eq!(hex.len(), 7);
            assert_eq!(parse_hex(&hex), Some(color));
        }
        assert_eq!(parse_hex("not a color"), None);
    }

    #[test]
    fn annotations_merge_multi_quad_groups() {
        let highlights = [
            highlight(0.1, 0.1, 0.3, 0.14, 7),
            highlight(0.1, 0.2, 0.3, 0.24, 7),
            highlight(0.6, 0.6, 0.8, 0.64, 0),
            highlight(0.1, 0.1, 0.2, 0.14, 0),
        ];
        let grouped = group_annotations(&highlights);
        assert_eq!(grouped.len(), 3);
        assert_eq!(grouped[0].rects.len(), 2, "group 7 is one annotation");
        assert_eq!(grouped[1].rects.len(), 1);
    }

    #[test]
    fn highlights_are_sorted_into_reading_order() {
        let mut second_page = highlight(0.1, 0.1, 0.2, 0.14, 0);
        second_page.page = 2;
        let highlights = [second_page, highlight(0.6, 0.6, 0.8, 0.64, 0), highlight(0.1, 0.1, 0.2, 0.14, 0)];
        let grouped = group_annotations(&highlights);
        assert_eq!(grouped[0].page, 0);
        assert!(grouped[0].top() < grouped[1].top());
        assert_eq!(grouped[2].page, 2);
    }

    #[test]
    fn annotation_text_extracts_covered_glyphs() {
        let rects = [highlight(0.09, 0.09, 0.15, 0.15, 1)];
        assert_eq!(annotation_text(&glyphs(), &rects), "ab");

        let both = [highlight(0.09, 0.09, 0.15, 0.25, 1)];
        assert_eq!(annotation_text(&glyphs(), &both), "ab\ncd");
    }

    #[test]
    fn annotation_text_is_empty_for_scanned_pages() {
        assert_eq!(annotation_text(&[], &[highlight(0.0, 0.0, 1.0, 1.0, 1)]), "");
    }

    #[test]
    fn review_contains_notes_pages_and_quotes() {
        let annotations = vec![
            ReviewAnnotation {
                page: 0,
                color: theme::highlight_colors()[0],
                text: "first line\nsecond line".into(),
            },
            ReviewAnnotation {
                page: 2,
                color: theme::highlight_colors()[1],
                text: String::new(),
            },
        ];
        let review = review_markdown("book.pdf", 3, "# My notes\n\nImportant.", &annotations, "1.2.3");
        assert!(review.starts_with("# APV review: book.pdf"));
        assert!(review.contains("## Notes"));
        assert!(review.contains("# My notes"));
        assert!(review.contains("### Page 1"));
        assert!(review.contains("**Yellow highlight**"));
        assert!(review.contains("> first line"));
        assert!(review.contains("> second line"));
        assert!(review.contains("### Page 3"));
        assert!(review.contains("_Area highlight (no text layer)._"));
    }

    #[test]
    fn review_handles_empty_notes_and_highlights() {
        let review = review_markdown("empty.pdf", 1, "   ", &[], "1.0.0");
        assert!(review.contains("_No notes._"));
        assert!(review.contains("_No highlights._"));
        assert!(review.contains("(1 page)"));
    }

    #[test]
    #[ignore = "requires a real PDF via APV_TEST_PDF and the pdfium library"]
    fn sidecar_round_trip_against_a_real_pdf() {
        let pdf = std::env::var("APV_TEST_PDF").expect("set APV_TEST_PDF");
        let document = Document::open(&pdf).expect("open test PDF");
        let color = theme::highlight_colors()[0];
        let highlights =
            vec![HighlightRect::new(0, 0.0, 0.0, 1.0, 1.0, color).with_group(42)];

        let sidecar = std::env::temp_dir().join("apv-real-pdf-sidecar.json");
        save(&sidecar, &document, &highlights).unwrap();
        let loaded = load(&sidecar).unwrap();
        let _ = std::fs::remove_file(&sidecar);

        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].group, 42);
        assert_eq!(loaded[0].color, color);

        let review = collect_review(&document, &highlights);
        assert_eq!(review.len(), 1);
        assert!(
            !review[0].text.trim().is_empty(),
            "highlighted text is reconstructed from the glyph layer"
        );
        let markdown = review_markdown(
            document.file_name(),
            document.page_count(),
            "review notes",
            &review,
            "test",
        );
        assert!(markdown.contains("## Notes"));
        assert!(markdown.contains("### Page 1"));
        assert!(markdown.contains("**Yellow highlight**"));
        assert!(markdown.contains("> "));
    }

    #[test]
    fn missing_sidecar_loads_as_empty() {
        let path = std::env::temp_dir().join("apv-missing-annotations-test.json");
        let _ = std::fs::remove_file(&path);
        assert!(load(&path).unwrap().is_empty());
    }

    #[test]
    fn malformed_sidecar_is_rejected() {
        let path = std::env::temp_dir().join("apv-malformed-annotations-test.json");
        std::fs::write(&path, b"{not json").unwrap();
        let result = load(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
    }

    #[test]
    fn sidecar_writes_atomically() {
        let path = std::env::temp_dir().join("apv-atomic-annotations-test.json");
        let _ = std::fs::remove_file(&path);
        write_atomic(&path, b"hello").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        write_atomic(&path, b"world").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"world");
        let _ = std::fs::remove_file(&path);
    }
}
