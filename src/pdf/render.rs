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
// TODO(perf): size this in megabytes rather than page counts, and evict by
// distance from the viewport instead of insertion order.
const PAGE_CACHE_CAPACITY: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PageCacheKey {
    page: usize,
    width_px: i32,
}

/// A tiny FIFO cache of rendered pages, keyed on (page, render width).
///
/// Good enough to make scrolling smooth - each page rasterizes once per zoom
/// level - and deliberately simple. See the TODOs for the real design.
pub struct PageCache {
    capacity: usize,
    entries: HashMap<PageCacheKey, Arc<RenderImage>>,
    insertion_order: VecDeque<PageCacheKey>,
}

impl Default for PageCache {
    fn default() -> Self {
        Self::new(PAGE_CACHE_CAPACITY)
    }
}

impl PageCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            insertion_order: VecDeque::new(),
        }
    }

    pub fn get(&self, page: usize, width_px: i32) -> Option<Arc<RenderImage>> {
        self.entries
            .get(&PageCacheKey { page, width_px })
            .cloned()
    }

    pub fn insert(&mut self, page: usize, width_px: i32, image: Arc<RenderImage>) {
        let key = PageCacheKey { page, width_px };
        if self.entries.insert(key, image).is_none() {
            self.insertion_order.push_back(key);
        }
        while self.entries.len() > self.capacity {
            let Some(evicted) = self.insertion_order.pop_front() else {
                break;
            };
            self.entries.remove(&evicted);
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
        cache.insert(0, 800, first.clone());
        assert!(cache.get(0, 800).is_some_and(|hit| Arc::ptr_eq(&hit, &first)));
        assert!(cache.get(0, 900).is_none());
        assert!(cache.get(1, 800).is_none());
    }

    #[test]
    fn cache_evicts_the_oldest_entry() {
        let mut cache = PageCache::new(2);
        cache.insert(0, 800, image());
        cache.insert(1, 800, image());
        cache.insert(2, 800, image());

        assert!(cache.get(0, 800).is_none(), "oldest entry is evicted");
        assert!(cache.get(1, 800).is_some());
        assert!(cache.get(2, 800).is_some());
    }

    #[test]
    fn replacing_a_key_keeps_its_fifo_position() {
        let mut cache = PageCache::new(2);
        cache.insert(0, 800, image());
        cache.insert(1, 800, image());
        // Replacing page 0 does not make it newly inserted: it is still the
        // oldest entry and is evicted first.
        cache.insert(0, 800, image());
        cache.insert(2, 800, image());

        assert!(cache.get(0, 800).is_none());
        assert!(cache.get(1, 800).is_some());
        assert!(cache.get(2, 800).is_some());
    }

    #[test]
    fn capacity_is_at_least_one() {
        let mut cache = PageCache::new(0);
        cache.insert(0, 800, image());
        assert!(cache.get(0, 800).is_some());
    }
}
