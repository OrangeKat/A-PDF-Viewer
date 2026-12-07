//! PDF support, backed by Pdfium through the [`pdfium_render`] crate
//! (<https://github.com/ajrcarey/pdfium-render>).
//!
//! - [`pdfium`] — how the native library is found and initialized (once per
//!   process; pdfium-render owns a global bindings singleton).
//! - [`document`] — what the rest of the app talks to: an open file, its page
//!   geometry, and page rasterization with a small cache.
//! - [`render`] — the bitmap-to-texture details, exposed as one function.

pub mod document;
pub mod pdfium;
pub mod render;

pub use document::Document;
