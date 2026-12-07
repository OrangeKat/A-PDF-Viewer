# pdf-viewer

A minimal, fast, keyboard-first PDF viewer built with
[GPUI](https://gpui.rs) (Zed's GPU-accelerated UI framework) and
[Pdfium](https://github.com/google/pdfium) (Chrome's PDF engine) via
[pdfium-render](https://github.com/ajrcarey/pdfium-render).

**Status:** project skeleton. The full pipeline works end to end — open a
file, render pages to GPU textures, scroll, zoom — and the interesting
performance work is mapped out in `TODO` comments (and below).

## Project layout

```
src/
├── main.rs          Entry point: window creation, CLI arg, focus
├── viewer.rs        Root view: state, layout, actions, scrolling, zoom
├── toolbar.rs       Top bar: file name, page indicator, zoom, errors
├── page.rs          One page as an element (image, or placeholder on error)
├── theme.rs         Colors and shared styling knobs
└── pdf/
    ├── mod.rs       Module map
    ├── pdfium.rs    Native library discovery + process-wide init
    ├── document.rs  Document: page geometry, cache, render entry point
    └── render.rs    Pdfium bitmap → gpui image, page cache
```

The UI layer never touches pdfium directly; it only talks to `pdf::Document`.
That boundary is where a different backend (pure-Rust `pdf` + renderer, mupdf,
…) would slot in.

## Getting the pdfium binary

pdfium-render loads the native library at **runtime**; you provide the binary:

1. Download a build from
   [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases).
   Use the build matching pdfium-render's `pdfium_latest` feature (see the
   [pdfium-render README](https://github.com/ajrcarey/pdfium-render) for the
   current build number) for guaranteed compatibility.
2. Put it in one of these places (checked in this order):
   - anywhere, via `export PDFIUM_LIBRARY_PATH=/path/to/libpdfium.so`
   - `./libs/libpdfium.so` (Linux) / `./libs/pdfium.dll` (Windows) /
     `./libs/libpdfium.dylib` (macOS) — the `libs/` folder is gitignored for
     exactly this
   - a system library path

Without the library, the app still runs — you'll get a clear error instead
of pages.

## Building and running

```sh
cargo run -- path/to/document.pdf
# or start it empty and press Ctrl+O
```

Release builds are where "fast" starts: `cargo run --release -- file.pdf`.

Linux system requirements: gpui links against XCB and xkbcommon. On
Debian/Ubuntu:

```sh
sudo apt install libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev
```

gpui renders through `blade` (Vulkan), so you also need a working Vulkan
driver; everything else — X11 client, text stack, font discovery — is pure
Rust. On Wayland, gpui runs natively; if your compositor speaks a protocol
version its client rejects (`UnsupportedVersion` panic), unset
`WAYLAND_DISPLAY` to fall back to X11/XWayland.

### Dependency note (December 2026)

`libc 0.2.190` removed the Linux `ENOATTR` alias, which breaks the old
`xattr 0.2.3` that gpui 0.2.2 still pulls in through its tar dependency
(`error[E0425]: cannot find value ENOATTR in crate ::libc`). Until gpui's
tree moves past xattr 0.2, `Cargo.lock` pins two transitive deps to the
last compatible versions:

```sh
cargo update -p getrandom@0.4.4 --precise 0.4.3   # requires libc ^0.2.190
cargo update -p mio@1.2.5 --precise 1.2.4        # requires libc ^0.2.190
cargo update -p libc --precise 0.2.189
```

If a plain `cargo update` later succeeds without those pins, the ecosystem
fixed itself — drop them.


## Keybindings

| Key                            | Action                          |
|--------------------------------|---------------------------------|
| `Ctrl+O`                       | Open a file                     |
| `j` / `k`, `↓` / `↑`           | Scroll down / up                |
| `Space` / `Shift+Space`        | Next / previous page            |
| `PgDn` / `PgUp`, `→` / `←`     | Next / previous page            |
| `g` / `Home`                   | First page                      |
| `Shift+G` / `End`              | Last page                       |
| `Ctrl+=` / `Ctrl+-`            | Zoom in / out                   |
| `Ctrl+0`                       | Reset zoom                      |
| `Ctrl+Q`                       | Quit                            |

Mouse wheel scrolling works out of the box (gpui's scroll container).
Bindings are scoped to the viewer's key context and registered in
`viewer.rs::init` — rebind them there.

## Roadmap

Roughly in the order they'd pay off:

- **Background page rendering** — pages currently rasterize on the UI thread
  with a FIFO cache (`src/pdf/render.rs`). Move rendering off-thread, paint
  placeholders immediately, and swap images in as they land.
- **Virtualized page list** — every page is laid out eagerly today. Swap the
  page column for gpui's `uniform_list`/`list`, or window it around the
  viewport (the math in `viewer.rs` already knows every page's height).
- **Fit-to-width / fit-page zoom** — pages render at a fixed base width;
  drive it from `window.viewport_size()` instead, recompute on resize.
- **Ctrl+wheel zoom** — needs care not to double-handle wheel events with
  the scroll container; gpui's `on_scroll_event` is the hook.
- **File drops** — gpui ships a drag-and-drop example to copy from.
- **Password-protected files**, **document outline/bookmarks**, **text
  search** (pdfium-render exposes page text), **recent files / tabs**.

## License note

Pdfium is BSD-3-Clause; pdfium-render is MIT OR Apache-2.0. Nothing here
decides *your* app's license — pick one when this stops being a skeleton.
