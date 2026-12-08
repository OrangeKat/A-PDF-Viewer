//! An open PDF: page geometry, rendering, and the page cache.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{anyhow, Result};
use gpui::RenderImage;
use pdfium_render::prelude::*;

use super::{
    pdfium,
    render::{self, PageCache},
};

/// A single text glyph on a page, in page fractions (0..=1, origin at the
/// top-left, the same space highlights use). Pages without a text layer
/// (scanned documents) yield an empty list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// The glyph's character, used to reconstruct selected text.
    pub ch: char,
}

/// How many pages of extracted glyph boxes to keep. Selection and the
/// highlighter only need the visible page, so old entries are dropped to keep
/// memory flat in long documents.
const GLYPH_CACHE_PAGES: usize = 64;

/// A small FIFO cache of extracted glyph boxes, keyed by page.
#[derive(Default)]
struct GlyphCache {
    entries: HashMap<usize, Arc<Vec<CharBox>>>,
    order: VecDeque<usize>,
}

impl GlyphCache {
    fn get(&self, page: usize) -> Option<Arc<Vec<CharBox>>> {
        self.entries.get(&page).cloned()
    }

    fn insert(&mut self, page: usize, boxes: Arc<Vec<CharBox>>) {
        if self.entries.insert(page, boxes).is_none() {
            self.order.push_back(page);
        }
        while self.entries.len() > GLYPH_CACHE_PAGES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }
}

/// Geometry of one page, in PDF points (1 pt = 1/72").
///
/// Captured once at open time so layout never has to round-trip through
/// pdfium: scrolling and zoom math work purely from this array.
#[derive(Clone, Copy, Debug)]
pub struct PageInfo {
    pub width_pt: f32,
    pub height_pt: f32,
}

impl PageInfo {
    /// The page's height when rendered `width` pixels wide (aspect preserved).
    pub fn height_at_width(&self, width: f32) -> f32 {
        if self.width_pt <= 0.0 {
            0.0
        } else {
            width * self.height_pt / self.width_pt
        }
    }
}

/// A loaded PDF document.
///
/// Cheap to hold: pdfium loads pages lazily, so opening is O(1) for most
/// files and page data only materializes when a page is rendered.
///
/// Rendering takes `&self` (the page cache is interiorly mutable), so any
/// view can rasterize pages from a shared borrow - important, because two
/// windows render the same document.
// TODO: prompt for a password when pdfium rejects the file with
// `PdfiumError::PasswordRequired` instead of surfacing a raw error.
pub struct Document {
    pdf: PdfDocument<'static>,
    path: PathBuf,
    pages: Vec<PageInfo>,
    cache: RefCell<PageCache>,
    chars: RefCell<GlyphCache>,
}

impl Document {
    /// Opens the file at `path` and captures its page geometry.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let pdfium = pdfium::pdfium()?;
        let pdf = pdfium
            .load_pdf_from_file(path, None)
            .map_err(|error| anyhow!("failed to open {}: {error}", path.display()))?;

        let pages = pdf
            .pages()
            .iter()
            .map(|page| PageInfo {
                width_pt: page.width().value,
                height_pt: page.height().value,
            })
            .collect();

        Ok(Self {
            pdf,
            path: path.to_path_buf(),
            pages,
            cache: RefCell::new(PageCache::default()),
            chars: RefCell::new(GlyphCache::default()),
        })
    }

    /// The file this document was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Best-effort display name for the document.
    pub fn file_name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("document")
    }

    /// Number of pages in the document.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Page geometry, in document order.
    pub fn pages(&self) -> &[PageInfo] {
        &self.pages
    }

    /// Rasterize page `index` (0-based) `width_px` pixels wide, cached.
    ///
    /// Results are cached per (page, width). Rendering happens on the calling
    /// thread - see `render.rs` for the background-rendering plan.
    pub fn render_page(&self, index: usize, width_px: i32) -> Result<Arc<RenderImage>> {
        if let Some(hit) = self.cache.borrow().get(index, width_px) {
            return Ok(hit);
        }
        let image = render::page_to_image(&self.pdf, index, width_px)?;
        let bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
        self.cache
            .borrow_mut()
            .insert(index, width_px, image.clone(), bytes);
        Ok(image)
    }

    /// The text glyph boxes of a page, extracted once and cached. Used by
    /// the text highlighter to snap selections to actual text (the way
    /// Firefox's PDF viewer does). Empty when the page has no text layer.
    pub fn page_char_boxes(&self, index: usize) -> Arc<Vec<CharBox>> {
        if let Some(hit) = self.chars.borrow().get(index) {
            return hit;
        }
        let boxes = Arc::new(self.extract_char_boxes(index).unwrap_or_default());
        self.chars.borrow_mut().insert(index, boxes.clone());
        boxes
    }

    fn extract_char_boxes(&self, index: usize) -> Result<Vec<CharBox>> {
        let Some(info) = self.pages.get(index) else {
            return Ok(Vec::new());
        };
        if info.width_pt <= 0.0 || info.height_pt <= 0.0 {
            return Ok(Vec::new());
        }

        let page = self.pdf.pages().get(index as i32)?;
        let text = page.text()?;
        let chars = text.chars();

        let mut boxes = Vec::new();
        for char_index in 0..chars.len() {
            let Ok(glyph) = chars.get(char_index) else {
                continue;
            };
            // Control characters carry no useful geometry; regular spaces
            // are kept so copied selections preserve word gaps.
            let Some(ch) = glyph.unicode_char() else {
                continue;
            };
            if ch.is_control() {
                continue;
            }
            let Ok(bounds) = glyph.loose_bounds() else {
                continue;
            };
            // PdfRect has no position accessors; go through its quad points.
            let quad = PdfQuadPoints::from_rect(&bounds);
            let x0 = quad.left().value / info.width_pt;
            let x1 = quad.right().value / info.width_pt;
            // PDF space is y-up; our fractions are y-down (top-left origin).
            let y0 = 1.0 - quad.top().value / info.height_pt;
            let y1 = 1.0 - quad.bottom().value / info.height_pt;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            boxes.push(CharBox {
                x0: x0.clamp(0.0, 1.0),
                y0: y0.clamp(0.0, 1.0),
                x1: x1.clamp(0.0, 1.0),
                y1: y1.clamp(0.0, 1.0),
                ch,
            });
        }
        Ok(boxes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph() -> CharBox {
        CharBox {
            x0: 0.0,
            y0: 0.0,
            x1: 0.1,
            y1: 0.1,
            ch: 'a',
        }
    }

    #[test]
    fn page_height_preserves_aspect_ratio() {
        let page = PageInfo {
            width_pt: 612.0,
            height_pt: 792.0,
        };
        let height = page.height_at_width(800.0);
        assert!((height - 800.0 * 792.0 / 612.0).abs() < 1e-4);
        assert_eq!(PageInfo { width_pt: 0.0, height_pt: 792.0 }.height_at_width(800.0), 0.0);
    }

    #[test]
    fn glyph_cache_evicts_the_oldest_page() {
        let mut cache = GlyphCache::default();
        for page in 0..GLYPH_CACHE_PAGES {
            cache.insert(page, Arc::new(vec![glyph()]));
        }
        cache.insert(GLYPH_CACHE_PAGES, Arc::new(vec![glyph()]));

        assert!(cache.get(0).is_none(), "oldest page is dropped");
        assert!(cache.get(1).is_some());
        assert!(cache.get(GLYPH_CACHE_PAGES).is_some());
    }

    #[test]
    fn glyph_cache_replacement_does_not_grow_the_order() {
        let mut cache = GlyphCache::default();
        for _ in 0..(GLYPH_CACHE_PAGES * 2) {
            cache.insert(0, Arc::new(vec![glyph()]));
        }
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.order.len(), 1);
    }
}
