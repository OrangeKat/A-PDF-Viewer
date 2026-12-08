// No console window alongside the GUI on Windows. Release builds only, so
// `cargo run` during development keeps its terminal output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! APV - a pdf viewer. A minimal, fast, keyboard-first PDF viewer.
//!
//! Stack: [GPUI](https://gpui.rs) (Zed's GPU-accelerated UI framework) for the
//! interface, [Pdfium](https://github.com/google/pdfium) via
//! [`pdfium-render`](https://github.com/ajrcarey/pdfium-render) for document
//! handling and rasterization.
//!
//! Module map:
//!
//! | Module           | Responsibility                                            |
//! |------------------|-----------------------------------------------------------|
//! | [`pdf`]          | Pdfium lifecycle, document access, page rasterization     |
//! | [`viewer`]       | Root view: state, layout, tools, scrolling, zoom           |
//! | [`notes`]        | The markdown notes editor (split pane)                    |
//! | [`presentation`] | The audience-facing presentation window                   |
//! | [`highlight`]    | Highlight annotation model                                |
//! | [`markdown`]     | Tiny markdown model used to style notes live              |
//! | [`update`]       | Self-updates: manifest, download, swap, restart            |
//! | [`annotations`]  | Highlight sidecar persistence and review export           |
//! | [`toolbar`]      | Tools, swatches, position, zoom readouts                  |
//! | [`titlebar`]     | The custom titlebar and window controls                   |
//! | [`selection`]    | Text selection over the glyph layer                       |
//! | [`scrollbar`]    | Custom scrollbar thumb geometry                           |
//! | [`page`]         | A single page: image, overlays, mouse wiring              |
//! | [`theme`]        | Catppuccin Mocha palette and styling constants            |
//!
//! Entry point: see [`main`].

mod annotations;
mod highlight;
mod markdown;
mod notes;
mod page;
mod pdf;
mod presentation;
mod scrollbar;
mod selection;
mod theme;
mod titlebar;
mod toolbar;
mod update;
mod viewer;
mod win32;

use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};

use crate::{notes::NotesEditor, presentation::PresentationView, viewer::PdfViewer};

fn main() {
    // Optional arguments: a file to open, and `--demo` to seed sample
    // content (highlights, notes, split pane) for a quick look.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo = args.iter().any(|arg| arg == "--demo");
    let initial_path = args
        .iter()
        .filter(|arg| !arg.starts_with('-'))
        .map(PathBuf::from)
        .next();

    // Remove any leftovers from a previous self-update (the parked `.old`
    // binary, a partial `.download`), then start the app.
    update::clean_up_leftovers();

    Application::new().run(move |cx: &mut App| {
        // Keybindings are scoped per key context; see each view's `init`.
        PdfViewer::init(cx);
        NotesEditor::init(cx);
        PresentationView::init(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(840.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("APV v{}", update::current_version()).into()),
                // Windows/macOS: the app draws its own themed titlebar
                // (see `viewer::CUSTOM_TITLEBAR`).
                appears_transparent: viewer::CUSTOM_TITLEBAR,
                ..Default::default()
            }),
            window_min_size: Some(size(px(700.), px(420.))),
            ..Default::default()
        };

        let window = cx
            .open_window(options, |_, cx| {
                let viewer = cx.new(PdfViewer::new);
                // The notes editor needs a weak handle back to the viewer,
                // which only exists once the entity above is created.
                viewer.update(cx, |viewer, cx| viewer.wire_notes(cx));
                viewer
            })
            .unwrap();

        window
            .update(cx, |viewer, window, cx| {
                if let Some(path) = initial_path {
                    viewer.load_path(path, cx);
                }
                if demo {
                    viewer.enable_demo(cx);
                    viewer.open_presentation(cx);
                }
                // Keyboard input is dispatched to the focused view. Focus
                // the page column so the plain-letter bindings are live.
                window.focus(&viewer.pages_focus_handle(cx));
                // Quietly look for a newer release; the toolbar shows an
                // Update button when one is offered.
                viewer.check_updates_silently(cx);
                cx.activate(true);
            })
            .unwrap();
    });
}
