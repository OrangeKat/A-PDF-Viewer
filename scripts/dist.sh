#!/usr/bin/env bash
# Assembles a portable distribution of APV for the platform you're building
# on: a folder (and zip) containing the release binary, the matching pdfium
# library under libs/, and the README.
#
# Usage:
#   scripts/dist.sh [output-dir]     # default: dist/
#
# Environment:
#   PDFIUM_BUILD  pdfium build to bundle (default: 8179, matching
#                 pdfium-render's pdfium_latest feature — keep in sync)
#
# On Linux this needs the link-time XCB/xkbcommon dev packages (see README)
# and `zip`. Cross-compiling Windows from Linux works for debug builds
# (cargo build --target x86_64-pc-windows-gnu) but release Windows builds
# need fxc.exe — use the CI workflow for those.

set -euo pipefail

cd "$(dirname "$0")/.."
OUT_DIR="${1:-dist}"
PDFIUM_BUILD="${PDFIUM_BUILD:-8179}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

case "$(uname -s)" in
    Linux) PLATFORM="linux-x64"; PDFIUM_KIND="linux-x64"; BINARY=apv ;;
    MINGW*|MSYS*|CYGWIN*) PLATFORM="windows-x64"; PDFIUM_KIND="win-x64"; BINARY=apv.exe ;;
    *) echo "unsupported platform: $(uname -s) — build on Linux, Windows, or use CI" >&2; exit 1 ;;
esac

echo "==> building release binary (apv v$VERSION, $PLATFORM)"
cargo build --release

STAGE="$OUT_DIR/apv-v$VERSION-$PLATFORM"
mkdir -p "$STAGE/libs"

echo "==> copying binary"
cp "target/release/$BINARY" "$STAGE/$BINARY"

echo "==> fetching pdfium (build $PDFIUM_KIND @$PDFIUM_BUILD)"
if [ "$PLATFORM" = "windows-x64" ]; then
    curl -fL -o /tmp/pdfium-dist.zip \
        "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F${PDFIUM_BUILD}/pdfium-${PDFIUM_KIND}.zip"
    unzip -o /tmp/pdfium-dist.zip -d /tmp/pdfium-dist
else
    curl -fL -o /tmp/pdfium-dist.tgz \
        "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F${PDFIUM_BUILD}/pdfium-${PDFIUM_KIND}.tgz"
    tar xzf /tmp/pdfium-dist.tgz -C /tmp/pdfium-dist --one-top-level 2>/dev/null || \
        mkdir -p /tmp/pdfium-dist && tar xzf /tmp/pdfium-dist.tgz -C /tmp/pdfium-dist
fi
cp /tmp/pdfium-dist/lib/libpdfium.* "$STAGE/libs/"

cp README.md "$STAGE/"

echo "==> zipping"
rm -f "$STAGE.zip"
(cd "$(dirname "$STAGE")" && zip -r "$(basename "$STAGE").zip" "$(basename "$STAGE")" >/dev/null)

# On Windows with Inno Setup installed, also build the installer
# (requires the staged folder above at stage/windows-x64, which matches
# the .iss file's expectations).
if [ "$PLATFORM" = "windows-x64" ]; then
    if command -v iscc >/dev/null 2>&1; then
        echo "==> building the Windows installer"
        mkdir -p stage && rm -rf stage/windows-x64 && cp -r "$STAGE" stage/windows-x64
        iscc /DMyAppVersion="$VERSION" packaging/windows/apv.iss
    else
        echo "==> iscc not found (Inno Setup); skipping the installer"
    fi
fi

echo
echo "Done: $STAGE (and $STAGE.zip)"
echo "Unzip anywhere and run: ./$BINARY document.pdf"
