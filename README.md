# pdf-viewer

A minimal, fast, keyboard-first PDF viewer built with
[GPUI](https://gpui.rs) (Zed's GPU-accelerated UI framework) and
[Pdfium](https://github.com/google/pdfium) (Chrome's PDF engine) via
[pdfium-render](https://github.com/ajrcarey/pdfium-render).

**What works:** open and render PDFs, smooth scrolling, zoom, a highlighter
with a color picker, a markdown notes pane beside the document, and a
presentation window for screen sharing. See the keybinding table below.

## Features

- **Highlighter** — press `h` (or click the toolbar), drag over a page to lay
  down a translucent highlight; pick colors from the swatches; right-click a
  highlight to erase it; `Esc` returns to the select tool. Highlights are
  app-level annotations (kept in memory, not written into the PDF file).
- **Notes pane** — `Ctrl+N` toggles a markdown editor beside the document.
  It styles headings, lists, quotes, code fences, `**bold**`, `*italic*` and
  `` `code` `` as you type, and autosaves to a sidecar file next to the PDF
  (`thing.pdf.notes.md`), loading it back on open.
- **Presentation mode** — `F5` opens a second window showing only the PDF,
  fit to that window's width, tracking the page you're on. Screen-share
  *that window* in your meeting app while you keep the main window — notes
  included — for yourself. Page keys work in either window; `Esc` closes it.

Tip: `pdf-viewer --demo file.pdf` seeds sample highlights, notes, the split
pane and the presentation window so you can see everything at once.

## Project layout

```
src/
├── main.rs           Entry point: window creation, CLI args, focus
├── viewer.rs         Root view: state, layout, tools, scrolling, zoom
├── notes.rs          Markdown notes editor (custom gpui text element)
├── markdown.rs       Tiny markdown model used to style notes live
├── presentation.rs   The audience-facing presentation window
├── highlight.rs      Highlight annotation model (page-fraction rects)
├── toolbar.rs        Top bar: tools, swatches, page/zoom, pane controls
├── page.rs           One page: image + highlight overlay + mouse wiring
├── theme.rs          Colors and shared styling knobs
└── pdf/
    ├── mod.rs        Module map
    ├── pdfium.rs     Native library discovery + process-wide init
    ├── document.rs   Document: page geometry, cache, render entry point
    └── render.rs     Pdfium bitmap → gpui image, page cache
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

## Architecture notes

A few decisions worth knowing before you dig in:

- **Rendering is read-only.** `Document::render_page` takes `&self` (the page
  cache is interiorly mutable), because two windows render the same document
  concurrently. Relatedly, the presentation window never *updates* the
  viewer entity from its render — gpui forbids re-entering an entity that is
  mid-update, so opening that window is deferred past the current update.
- **Key dispatch is depth-based.** The page column has its own focus handle
  and `Pages` key context; plain-letter bindings hang there so they lose to
  text input when the notes editor (a descendant of the viewer's root) has
  focus. Modifier bindings stay on the root context and work everywhere.
- **Mouse coordinates land in page fractions.** Each page's on-screen bounds
  are recorded by its overlay canvas every frame; clicks are localized
  against those bounds, so highlights survive zoom and resize.


## Keybindings

Page keys are scoped to the page column, so they never steal typing in the
notes editor; modifier keys work everywhere.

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
| `h`                            | Toggle the highlighter          |
| *drag on page* / *right-click* | lay down / erase a highlight    |
| `Esc`                          | Cancel drag, back to select     |
| `Ctrl+N`                       | Toggle the notes pane           |
| `Ctrl+S`                       | Save notes now                  |
| `F5`                           | Open presentation window        |
| `Ctrl+Q`                       | Quit                            |

Mouse wheel scrolling works out of the box (gpui's scroll container), and the
presentation window follows your scrolling and paging. All bindings are
declared in `viewer.rs::init` (plus `notes.rs` and `presentation.rs` for their
own contexts) — rebind them there.

## Roadmap

Roughly in the order they'd pay off:

- **Background page rendering** — pages currently rasterize on the UI thread
  with a FIFO cache (`src/pdf/render.rs`). Move rendering off-thread, paint
  placeholders immediately, and swap images in as they land.
- **Virtualized page list** — every page is laid out eagerly today. Swap the
  page column for gpui's `uniform_list`/`list`, or window it around the
  viewport (the math in `viewer.rs` already knows every page's height).
- **Fit-to-width / fit-page zoom** — pages render at a fixed base width;
  drive it from `window.viewport_size()` instead, recompute on resize (the
  presentation window already does this).
- **Highlight persistence** — highlights live in memory; store them in the
  sidecar next to the notes (or export annotated PDFs via pdfium).
- **Ctrl+wheel zoom**, **file drops**, **password-protected files**,
  **document outline/bookmarks**, **text search** (pdfium-render exposes
  page text), **recent files / tabs**, and an **undo stack** for highlights.

## License note

Pdfium is BSD-3-Clause; pdfium-render is MIT OR Apache-2.0. Nothing here
decides *your* app's license — pick one when this stops being a skeleton.
