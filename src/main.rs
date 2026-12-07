//! pdf-viewer: a minimal, fast, keyboard-first PDF viewer.
//!
//! Stack: [GPUI](https://gpui.rs) (Zed's GPU-accelerated UI framework) for the
//! interface, [Pdfium](https://github.com/google/pdfium) via
//! [`pdfium-render`](https://github.com/ajrcarey/pdfium-render) for document
//! handling and rasterization.
//!
//! Module map:
//!
//! | Module      | Responsibility                                             |
//! |-------------|------------------------------------------------------------|
//! | [`pdf`]     | Pdfium lifecycle, document access, page rasterization       |
//! | [`viewer`]  | Root view: state, layout, key handling, scrolling, zoom     |
//! | [`toolbar`] | The top bar (file name, page indicator, zoom, errors)       |
//! | [`page`]    | A single page as an element (rendered image or placeholder) |
//! | [`theme`]   | Colors and shared styling knobs                             |
//!
//! Entry point: see [`main`].

mod page;
mod pdf;
mod theme;
mod toolbar;
mod viewer;

use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Application, Bounds, Focusable, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

use crate::viewer::PdfViewer;

fn main() {
    // Optional: open a file passed as the first CLI argument.
    let initial_path = std::env::args().nth(1).map(PathBuf::from);

    Application::new().run(|cx: &mut App| {
        // Keybindings are scoped to the viewer's key context; see viewer::init.
        PdfViewer::init(cx);

        let bounds = Bounds::centered(None, size(px(1100.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("PDF Viewer".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(480.), px(360.))),
            ..Default::default()
        };

        let window = cx
            .open_window(options, |_, cx| cx.new(PdfViewer::new))
            .unwrap();

        window
            .update(cx, |viewer, window, cx| {
                if let Some(path) = initial_path {
                    viewer.load_path(path, cx);
                }
                // Keyboard input is dispatched to the focused view, so focus
                // the viewer as soon as the window opens.
                window.focus(&viewer.focus_handle(cx));
                cx.activate(true);
            })
            .unwrap();
    });
}
