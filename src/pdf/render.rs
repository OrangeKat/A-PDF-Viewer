//! Rasterization: a Pdfium page into a gpui [`RenderImage`].
//!
//! The happy accident this module exploits: pdfium renders into **BGRA**
//! buffers, and gpui's image pipeline also expects **BGRA**, so page pixels
//! are handed over with zero channel swizzling. The one thing to remember is
//! to keep pdfium-render's *reverse byte order* option OFF (it is ON by
//! default, because it normalizes output to RGBA for the `image` crate).

use std::{collections::HashMap, collections::VecDeque, sync::Arc};

use anyhow::{anyhow, Result};
use gpui::RenderImage;
use pdfium_render::prelude::*;

/// How many rasterized pages to keep around, at most, per open document.
const PAGE_CACHE_CAPACITY: usize = 16;

/// Soft cap on raster memory per document. One page is always kept even if
/// it alone exceeds this, so a single oversized page still renders.
const PAGE_CACHE_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PageCacheKey {
    page: usize,
    width_px: i32,
}

struct CachedPage {
    image: Arc<RenderImage>,
    bytes: usize,
}

/// A tiny FIFO cache of rendered pages, keyed on (page, render width).
///
/// Good enough to make scrolling smooth - each page rasterizes once per zoom
/// level - and deliberately simple. Memory is bounded twice: by page count
/// and by the approximate byte size of the BGRA buffers, so a document full
/// of tall pages cannot grow the cache without limit.
pub struct PageCache {
    capacity: usize,
    max_bytes: usize,
    entries: HashMap<PageCacheKey, CachedPage>,
    insertion_order: VecDeque<PageCacheKey>,
    bytes: usize,
}

impl Default for PageCache {
    fn default() -> Self {
        Self::new(PAGE_CACHE_CAPACITY)
    }
}

impl PageCache {
    /// Creates a count-bounded cache with the default byte budget. Useful in
    /// tests and for callers that do not care about memory accounting.
    pub fn new(capacity: usize) -> Self {
        Self::with_budget(capacity, PAGE_CACHE_BYTES)
    }

    /// Creates a cache bounded by both entry count and total bytes.
    pub fn with_budget(capacity: usize, max_bytes: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            max_bytes,
            entries: HashMap::new(),
            insertion_order: VecDeque::new(),
            bytes: 0,
        }
    }

    pub fn get(&self, page: usize, width_px: i32) -> Option<Arc<RenderImage>> {
        self.entries
            .get(&PageCacheKey { page, width_px })
            .map(|cached| cached.image.clone())
    }

    /// Inserts a page image and its approximate byte size, evicting the
    /// oldest entries until both budgets are satisfied.
    pub fn insert(&mut self, page: usize, width_px: i32, image: Arc<RenderImage>, bytes: usize) {
        let key = PageCacheKey { page, width_px };
        if let Some(previous) = self.entries.insert(key, CachedPage { image, bytes }) {
            self.bytes = self.bytes.saturating_sub(previous.bytes);
        } else {
            self.insertion_order.push_back(key);
        }
        self.bytes = self.bytes.saturating_add(bytes);

        while (self.entries.len() > self.capacity || self.bytes > self.max_bytes)
            && self.entries.len() > 1
        {
            let Some(evicted) = self.insertion_order.pop_front() else {
                break;
            };
            if let Some(cached) = self.entries.remove(&evicted) {
                self.bytes = self.bytes.saturating_sub(cached.bytes);
            }
        }
    }
}

/// Rasterize `page` (0-based) of `pdf`, `width_px` pixels wide, aspect ratio
/// preserved, into a gpui-ready image.
// TODO(perf): this runs on whatever thread calls it, which today is the UI
// thread. The plan: render in the background (`cx.background_executor()`),
// publish placeholders immediately, and swap images in as they complete.
// pdfium-render's `thread_safe` feature serializes calls onto one thread, so
// measure before assuming background rendering helps.
pub fn page_to_image(pdf: &PdfDocument<'_>, page: usize, width_px: i32) -> Result<Arc<RenderImage>> {
    if width_px <= 0 {
        anyhow::bail!("page width must be positive, got {width_px}");
    }

    let pdf_page = pdf
        .pages()
        .get(page as i32)
        .map_err(|error| anyhow!("failed to open page {}: {error}", page + 1))?;

    let config = PdfRenderConfig::new()
        // Scale the page so its width is exactly `width_px`; height follows
        // the page's aspect ratio.
        .set_target_width(width_px)
        // Keep pdfium's native BGRA output: gpui's images are BGRA too, so
        // bytes transfer untouched. (The default is to reverse to RGBA.)
        .set_reverse_byte_order(false);

    let bitmap = pdf_page
        .render_with_config(&config)
        .map_err(|error| anyhow!("failed to render page {}: {error}", page + 1))?;

    let width = bitmap.width();
    let height = bitmap.height();
    if width <= 0 || height <= 0 {
        anyhow::bail!("pdfium returned a {width}x{height} bitmap");
    }

    // BGRA, tightly packed, width * height * 4 bytes.
    let bytes = bitmap.as_raw_bytes();
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, bytes)
        .ok_or_else(|| anyhow!("bitmap buffer size mismatch"))?;

    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Arc<RenderImage> {
        Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]))
    }

    #[test]
    fn cache_distinguishes_page_and_width() {
        let mut cache = PageCache::new(4);
        let first = image();
        cache.insert(0, 800, first.clone(), 100);
        assert!(cache.get(0, 800).is_some_and(|hit| Arc::ptr_eq(&hit, &first)));
        assert!(cache.get(0, 900).is_none());
        assert!(cache.get(1, 800).is_none());
    }

    #[test]
    fn cache_evicts_the_oldest_entry() {
        let mut cache = PageCache::new(2);
        cache.insert(0, 800, image(), 100);
        cache.insert(1, 800, image(), 100);
        cache.insert(2, 800, image(), 100);

        assert!(cache.get(0, 800).is_none(), "oldest entry is evicted");
        assert!(cache.get(1, 800).is_some());
        assert!(cache.get(2, 800).is_some());
    }

    #[test]
    fn replacing_a_key_keeps_its_fifo_position() {
        let mut cache = PageCache::new(2);
        cache.insert(0, 800, image(), 100);
        cache.insert(1, 800, image(), 100);
        // Replacing page 0 does not make it newly inserted: it is still the
        // oldest entry and is evicted first.
        cache.insert(0, 800, image(), 100);
        cache.insert(2, 800, image(), 100);

        assert!(cache.get(0, 800).is_none());
        assert!(cache.get(1, 800).is_some());
        assert!(cache.get(2, 800).is_some());
    }

    #[test]
    fn capacity_is_at_least_one() {
        let mut cache = PageCache::new(0);
        cache.insert(0, 800, image(), 100);
        assert!(cache.get(0, 800).is_some());
    }

    #[test]
    fn cache_evicts_when_over_the_byte_budget() {
        let mut cache = PageCache::with_budget(8, 250);
        cache.insert(0, 800, image(), 100);
        cache.insert(1, 800, image(), 100);
        assert!(cache.get(0, 800).is_some());

        cache.insert(2, 800, image(), 100);
        assert!(cache.get(0, 800).is_none(), "oldest entry frees its bytes");
        assert!(cache.get(1, 800).is_some());
        assert!(cache.get(2, 800).is_some());
    }

    #[test]
    fn replacing_an_entry_updates_its_byte_accounting() {
        let mut cache = PageCache::with_budget(8, 250);
        cache.insert(0, 800, image(), 200);
        // Replacing page 0 with a smaller image frees the difference.
        cache.insert(0, 800, image(), 50);
        cache.insert(1, 800, image(), 100);
        cache.insert(2, 800, image(), 100);
        assert!(cache.get(0, 800).is_some());
        assert!(cache.get(1, 800).is_some());
        assert!(cache.get(2, 800).is_some());
    }

    #[test]
    fn a_single_oversized_page_is_still_cached() {
        let mut cache = PageCache::with_budget(4, 50);
        cache.insert(0, 800, image(), 10_000);
        assert!(cache.get(0, 800).is_some());
    }
}
