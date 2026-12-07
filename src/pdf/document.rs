//! An open PDF: page geometry, rendering, and the page cache.

use std::{cell::RefCell, path::Path, path::PathBuf, sync::Arc};

use anyhow::{anyhow, Result};
use gpui::RenderImage;
use pdfium_render::prelude::*;

use super::{
    pdfium,
    render::{self, PageCache},
};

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
/// view can rasterize pages from a shared borrow — important, because two
/// windows render the same document.
// TODO: prompt for a password when pdfium rejects the file with
// `PdfiumError::PasswordRequired` instead of surfacing a raw error.
pub struct Document {
    pdf: PdfDocument<'static>,
    path: PathBuf,
    pages: Vec<PageInfo>,
    cache: RefCell<PageCache>,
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
        })
    }

    /// The file this document was opened from.
    // Part of the document API surface for upcoming features (recent files,
    // reveal-in-file-manager, reload-on-change); see the README roadmap.
    #[allow(dead_code)]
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
    /// thread — see `render.rs` for the background-rendering plan.
    pub fn render_page(&self, index: usize, width_px: i32) -> Result<Arc<RenderImage>> {
        if let Some(hit) = self.cache.borrow().get(index, width_px) {
            return Ok(hit);
        }
        let image = render::page_to_image(&self.pdf, index, width_px)?;
        self.cache.borrow_mut().insert(index, width_px, image.clone());
        Ok(image)
    }
}
