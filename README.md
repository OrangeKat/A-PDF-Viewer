<p align="center">
  <img src="assets/icon.svg" width="112" height="112" alt="APV icon"/>
</p>

<h1 align="center">APV - a pdf viewer</h1>

<p align="center">
  Minimal, fast, keyboard-first. Built with
  <a href="https://gpui.rs">GPUI</a> (Zed's GPU-accelerated UI framework) and
  <a href="https://github.com/google/pdfium">Pdfium</a> (Chrome's PDF engine)
  via <a href="https://github.com/ajrcarey/pdfium-render">pdfium-render</a>.
</p>

<p align="center">
  <a href="https://github.com/OrangeKat/A-PDF-Viewer/actions/workflows/release.yml">
    <img src="https://github.com/OrangeKat/A-PDF-Viewer/actions/workflows/release.yml/badge.svg" alt="Release workflow"/>
  </a>
</p>

**What works:** open and render PDFs, smooth scrolling, zoom, text selection
and copying, a highlighter with saved annotations, a markdown notes pane
beside the document, one-click review export, true fullscreen, and a
presentation window for screen sharing. See the keybinding table below.

## Install on Windows

Download the latest `apv-setup-<version>-windows-x64.exe` from
[Releases](https://github.com/OrangeKat/A-PDF-Viewer/releases) and run it.
The installer:

- installs **per-user**: `%LOCALAPPDATA%\Programs\APV`, no admin prompt;
- adds a Start-menu shortcut (optional desktop icon, optional `.pdf`
  association);
- registers a normal uninstaller (Settings → Apps).

Because the install folder is user-writable, `Ctrl+Shift+U` in the app
swaps in new versions **in place**: you never re-run the installer to
update (running a newer setup later also upgrades cleanly). Nothing is
written to the registry outside the standard uninstall/association keys.

Prefer no installer? Grab `apv-windows-x64.zip` instead, extract it
anywhere, and run `apv.exe` (keep the app started from its folder so the
bundled `libs\pdfium.dll` is found).

## Features

- **Text selection**: in Select mode, drag across a page to select text; the
  selection snaps to glyphs and paints one translucent band per line, with
  the I-beam cursor over text. `Ctrl+C` copies it to the clipboard, `Ctrl+A`
  selects the page in view, and `Esc` clears the selection. This works from
  the PDF's text layer, so scanned pages without OCR select nothing.
- **Highlighter**: press `h` (or click the toolbar) and drag over text: the
  selection snaps to the glyphs between the drag endpoints and merges into
  one translucent quad per line, the way Firefox's PDF viewer highlights
  (dragging over non-text - e.g. a scanned page - falls back to a free
  rectangle). The cursor is an I-beam over text and a crosshair elsewhere.
  Painting over an existing highlight replaces it instead of stacking;
  `Ctrl+Z` / `Ctrl+Shift+Z` undo and redo highlight edits, and right-click
  erases a whole annotation; `Esc` returns to the select tool. Highlights
  are app-level annotations, saved next to the PDF as `<file>.apv.json` and
  loaded automatically when the same PDF is reopened. The PDF itself is
  never modified.
- **Notes pane**: `Ctrl+N` toggles a markdown editor beside the document.
  Drag the divider between the pages and the notes to resize the pane
  (double-click it to reset). The **Preview / Edit** switch in the pane
  header renders the markdown with headings, lists, quotes and code; Edit
  shows the exact source and styles it live. **Both modes wrap at the pane
  edge** instead of running off the window. Notes autosave to a sidecar
  file next to the PDF (`thing.pdf.notes.md`), loading back on open.
- **Presentation mode**: `F5` opens a second, fullscreen window showing one
  full page at a time, like a slide deck (fit to the screen, never a partial
  scroll). Scrolling, paging or the mouse wheel in either window moves the
  audience view page by page. Screen-share *that window* in your meeting app
  while you keep the main window - notes included - for yourself. `F11`
  toggles windowed/fullscreen there; `Esc` closes it.
- **Fullscreen**: `F11` gives the page the whole monitor, hiding the titlebar
  and toolbar; `F11` or `Esc` restores the chrome. The maximize button (or a
  double click on the titlebar) maximizes and restores the window normally.
- **Review export**: `Ctrl+E` (or the **Export** button) writes a standalone
  markdown review: the notes verbatim, then every highlight grouped by page
  and color with the text it covers. A save dialog picks the destination;
  if the platform has no dialog, the file is written beside the PDF as
  `<file>.review.md`. This is the file to send to someone who does not have
  APV.
- **Themed chrome**: on Windows/macOS the titlebar is app-drawn and blends
  with the theme (drag, double-click to maximize/restore, window controls),
  and the page view uses a slim custom scrollbar. The palette is
  **Catppuccin Mocha**.

### Where your work is saved

Annotations live beside the PDF, so no data is written into the original
document:

- `<file>.apv.json` - highlights (geometry, color, grouping), saved after
  every change and loaded when the PDF is opened again.
- `<file>.notes.md` - the markdown notes, autosaved as you type.
- `<file>.review.md` - the exported review, written wherever you choose.

Keep these files next to the PDF and the work travels with it. All three
are plain text and reviewable outside APV.

Tip: `apv --demo file.pdf` seeds sample highlights, notes, the split
pane and the presentation window so you can see everything at once.

## Memory

Rasterized pages are cached with both a page-count and a 128 MB budget, and
extracted text glyphs are kept for at most 64 pages. Both caches are bounded,
so scrolling through a long document does not grow memory without limit; a
single page larger than the budget is still kept so it can render. The
graphics stack (gpui plus the platform's GPU backend) accounts for the
baseline usage. Very large scanned PDFs can still use a lot of memory inside
pdfium itself, proportional to the file.

## Project layout

```
src/
├── main.rs           Entry point: window creation, CLI args, focus
├── viewer.rs         Root view: state, layout, tools, scrolling, zoom
├── notes.rs          Markdown notes editor (custom gpui text element)
├── markdown.rs       Tiny markdown model used to style notes live
├── presentation.rs   The audience-facing presentation window
├── highlight.rs      Highlight annotation model (page-fraction rects)
├── update.rs         Self-updates: manifest, download, swap, restart
├── annotations.rs    Highlight sidecar persistence + review export
├── toolbar.rs        Tools, swatches, page/zoom readouts
├── titlebar.rs       Custom titlebar and window controls
├── selection.rs      Text selection over the glyph layer
├── scrollbar.rs      Custom scrollbar thumb geometry
├── page.rs           One page: image + overlays + mouse wiring
├── theme.rs          Catppuccin Mocha palette and styling constants
└── pdf/
    ├── mod.rs        Module map
    ├── pdfium.rs     Native library discovery + process-wide init
    ├── document.rs   Document: page geometry, cache, render entry point
    └── render.rs     Pdfium bitmap → gpui image, page cache

scripts/dist.sh                  Portable local packaging (binary + pdfium)
scripts/make_icon.py             Rasterizes assets/icon.svg -> PNG + Windows .ico
packaging/windows/apv.iss        Inno Setup script for the Windows installer
.github/workflows/release.yml    CI: Windows/Linux artifacts + update manifest
build.rs                         Version from git + embeds the Windows icon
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
   - `libs/libpdfium.so` (Linux) / `libs\pdfium.dll` (Windows) /
     `libs/libpdfium.dylib` (macOS) **next to the executable**: the layout
     the installer and portable packages ship, independent of the working
     directory
   - `./libs/` in the working directory (the developer layout)
   - a system library path

Without the library, the app still runs - you'll get a clear error instead
of pages.

## Building and running

```sh
cargo run -- path/to/document.pdf
# or start it empty and press Ctrl+O
```

Release builds are where "fast" starts: `cargo run --release -- file.pdf`.

**Windows:** install [Rust](https://rustup.rs) plus the Visual Studio
Build Tools (the "Desktop development with C++" workload), then `cargo run
--release -- file.pdf`. That's it - unlike Linux there are no extra system
libraries to install; gpui renders through Direct3D 12 and the pdfium
binary goes in `libs\pdfium.dll` (or anywhere on `PATH`) exactly as
documented above. `fxc.exe`, needed only to precompile gpui's shaders for
release builds, ships with the Windows SDK that comes with the Build
Tools. (Verified cross-compiling from Linux too: `cargo check
--target x86_64-pc-windows-gnu` passes for the whole tree, and debug
builds even link a runnable `.exe` - release builds from Linux still need
Windows' `fxc`, so use the CI workflow below for off-Windows releases.)

Linux system requirements: gpui links against XCB and xkbcommon. On
Debian/Ubuntu:

```sh
sudo apt install libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev
```

gpui renders through `blade` (Vulkan), so you also need a working Vulkan
driver; everything else - X11 client, text stack, font discovery - is pure
Rust. On Wayland, gpui runs natively; if your compositor speaks a protocol
version its client rejects (`UnsupportedVersion` panic), unset
`WAYLAND_DISPLAY` to fall back to X11/XWayland.

## Testing

`cargo test` runs the pure-logic suite; no display server or PDF file is
needed. It covers text-selection geometry and text reconstruction, highlight
rect math, page layout and visible page ranges, scrollbar thumb geometry,
version comparison and manifest parsing, and the markdown parser. These
double as regression tests for behavior that is easy to break while moving
code around (selection snapping, overlap replacement, scroll math).

## Self-updates (no reinstall)

The app updates itself in place: check the channel, download, verify,
swap, restart. It watches this project's GitHub releases by default.
**At startup it quietly checks the channel** and, when a newer release is
out, shows a one-click **Update vX.Y.Z** button in the bar (downloading,
verifying and restarting as below). `Ctrl+Shift+U` runs the same check on
demand. If a newer version is published, the app downloads it, checks its
sha256 (if the manifest lists one), moves it over the running executable
(a running binary can always be renamed, so this needs no install step)
and relaunches into the new version, which cleans up its own `.old`
leftover on startup. The toolbar shows what's happening.

To use a **different** channel (a fork, a mirror, or a local `file://`
manifest), set `PDF_VIEWER_UPDATE_URL`:

```sh
export PDF_VIEWER_UPDATE_URL=https://example.com/updates/manifest.json
```

On Windows, `setx PDF_VIEWER_UPDATE_URL "…"` persists it, but note that
already-running processes - Explorer included - keep their old
environment until you sign out and back in; a freshly opened terminal
inherits it immediately.

The manifest format (all fields of `downloads`/`sha256` are keyed by
platform):

```json
{
  "version": "1.2.17",
  "notes": "highlights now persist",
  "downloads": {
    "windows-x64": "https://…/apv.exe",
    "linux-x64": "https://…/apv"
  },
  "sha256": { "windows-x64": "…", "linux-x64": "…" }
}
```

The intended channel is a GitHub release: tag a major release
(`v1`, `v2`, … - see Versioning below) and the
[release workflow](.github/workflows/release.yml) builds Windows and
Linux artifacts, computes the hashes, and publishes `update-manifest.json`
alongside them. Users then point at the stable URL:

```sh
export PDF_VIEWER_UPDATE_URL=https://github.com/OrangeKat/A-PDF-Viewer/releases/latest/download/update-manifest.json
```

Downloads go through the system `curl` (HTTP/HTTPS without new native
dependencies; Windows 10 1803+ ships it in `System32`). Current integrity
story: HTTPS + optional sha256 - only use channels you control; signed
manifests are on the roadmap.

For a one-off portable install without any update channel,
`scripts/dist.sh` assembles a binary + pdfium + README archive on the
current platform.

## Versioning

Versions are derived from git, never hand-edited:

```
[latest major tag].[merge commits since that tag].[commits since that tag]
```

**Releases are automatic**: every push to `main` builds, packages, and
publishes a release tagged `v<computed version>` - ship a bugfix with a
commit, and installed apps pick it up with `Ctrl+Shift+U`. Superseded
runs are cancelled, so the newest commit is always the newest release.

Tags are reserved for **majors** (`v1`, `v2`, …): pushing one publishes
`N.0.0` and becomes the baseline for the counts. Everything after is
numbered automatically (`v1` + 2 merges + 17 commits → `1.2.17`). A
manual Actions → Release → Run workflow behaves like a push.

`build.rs` bakes the computed version into the binary
(shown in the title bar and toolbar, and reported to the update channel),
and the release workflow applies the same formula to the manifest. Note:
builds without git metadata (e.g. from a source tarball) fall back to
`0.0.0`.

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
fixed itself - drop them.

## Architecture notes

A few decisions worth knowing before you dig in:

- **Rendering is read-only.** `Document::render_page` takes `&self` (the page
  cache is interiorly mutable), because two windows render the same document
  concurrently. Relatedly, the presentation window never *updates* the
  viewer entity from its render - gpui forbids re-entering an entity that is
  mid-update, so opening that window is deferred past the current update.
- **Key dispatch is depth-based.** The page column has its own focus handle
  and `Pages` key context; plain-letter bindings hang there so they lose to
  text input when the notes editor (a descendant of the viewer's root) has
  focus. Modifier bindings stay on the root context and work everywhere.
- **Mouse coordinates land in page fractions.** Each page's on-screen bounds
  are recorded by its overlay canvas every frame; clicks are localized
  against those bounds, so highlights survive zoom and resize.
- **Text highlighting runs on cached glyph boxes.** Each page's character
  boxes are extracted once from pdfium's text layer into page fractions;
  drag endpoints find the nearest glyphs, and the reading-order range
  between them merges into one quad per text line. Pages without a text
  layer fall back to free rectangles.
- **Self-updates relaunch the staged path, not `current_exe()`.** On Linux
  `/proc/self/exe` follows the renamed inode and would relaunch the parked
  `.old` binary (Windows' `GetModuleFileName` snapshots the path at load,
  so it only works there by accident); the staged download also gets an
  explicit exec bit, which `fs::write` doesn't give it.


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
| `Ctrl+wheel`                   | Zoom in / out                   |
| `Ctrl+0`                       | Reset zoom                      |
| `h`                            | Toggle the highlighter          |
| *drag on page* / *right-click* | lay down / erase a highlight    |
| `Ctrl+Z` / `Ctrl+Shift+Z`      | Undo / redo highlight edits     |
| *drag in select mode*          | Select text                     |
| `Ctrl+C` / `Ctrl+A`            | Copy selection / select page    |
| `Esc`                          | Cancel, clear selection, select |
| `Ctrl+N`                       | Toggle the notes pane           |
| `Ctrl+S`                       | Save notes now                  |
| `F5`                           | Open presentation window        |
| `F11`                          | Toggle fullscreen               |
| `Ctrl+E`                       | Export notes + highlights       |
| `Ctrl+Shift+U`                 | Check for updates               |
| `Ctrl+Q`                       | Quit                            |

Mouse wheel scrolling works out of the box (gpui's scroll container), and the
presentation window follows your scrolling and paging. All bindings are
declared in `viewer.rs::init` (plus `notes.rs` and `presentation.rs` for their
own contexts) - rebind them there.

## Roadmap

Roughly in the order they'd pay off:

- **Background page rendering**: pages currently rasterize on the UI thread
  with a FIFO cache (`src/pdf/render.rs`). Move rendering off-thread, paint
  placeholders immediately, and swap images in as they land.
- **Virtualized page list**: every page is laid out eagerly today. Swap the
  page column for gpui's `uniform_list`/`list`, or window it around the
  viewport (the math in `viewer.rs` already knows every page's height).
- **Fit-to-width / fit-page zoom**: pages render at a fixed base width;
  drive it from `window.viewport_size()` instead, recompute on resize (the
  presentation window already does this).
- **Highlight persistence**: highlights live in memory; store them in the
  sidecar next to the notes (or export annotated PDFs via pdfium).
- **Signed updates**: the manifest is HTTPS + sha256 today; add a signature
  (e.g. minisign) so hostile channels can't ship binaries.
- **Ctrl+wheel zoom**, **file drops**, **password-protected files**,
  **document outline/bookmarks**, **text search** (pdfium-render exposes
  page text), and **recent files / tabs**.

## License

APV is dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option. The artwork in `assets/`
is part of the project and carries the same license.

Pdfium is BSD-3-Clause; pdfium-render is MIT OR Apache-2.0.
