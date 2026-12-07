//! Process-wide Pdfium lifecycle.
//!
//! `pdfium-render` links against the Pdfium library exactly once per process
//! (its bindings live in a global singleton), so all access funnels through
//! [`pdfium()`], which binds lazily on first use and then returns a cached
//! `&'static Pdfium`.
//!
//! The library is located in this order:
//!
//! 1. `$PDFIUM_LIBRARY_PATH` — explicit path to `libpdfium.so` / `pdfium.dll`
//!    / `libpdfium.dylib`,
//! 2. `libs/<platform library name>` **next to the executable** (the layout
//!    the installer and portable packages ship — independent of the working
//!    directory, so shortcuts and file associations work),
//! 3. `<platform library name>` next to the executable,
//! 4. `./libs/<platform library name>` — the developer layout (`cargo run`
//!    from the repo root),
//! 5. the system library path.
//!
//! Binaries are published at <https://github.com/bblanchon/pdfium-binaries>;
//! use the build matching pdfium-render's `pdfium_latest` feature (see its
//! README) for guaranteed API compatibility.

use std::{env, path::PathBuf, sync::OnceLock};

use anyhow::{anyhow, Result};
use pdfium_render::prelude::*;

/// Environment variable that overrides where Pdfium is loaded from.
pub const PDFIUM_LIBRARY_PATH_ENV: &str = "PDFIUM_LIBRARY_PATH";

/// Project-local directory checked for a vendored library.
pub const PDFIUM_LOCAL_DIR: &str = "libs";

static PDFIUM: OnceLock<Pdfium> = OnceLock::new();
static PDFIUM_ERROR: OnceLock<String> = OnceLock::new();

/// Returns the process-wide Pdfium instance, binding it on first use.
///
/// A failed bind is remembered: retries would only re-report the same error.
pub fn pdfium() -> Result<&'static Pdfium> {
    if let Some(pdfium) = PDFIUM.get() {
        return Ok(pdfium);
    }
    if let Some(error) = PDFIUM_ERROR.get() {
        return Err(anyhow!("{error}"));
    }

    match try_bind() {
        Ok(pdfium) => {
            let _ = PDFIUM.set(pdfium);
            Ok(PDFIUM.get().expect("pdfium was just set"))
        }
        Err(error) => {
            let _ = PDFIUM_ERROR.set(error.clone());
            Err(anyhow!("{error}"))
        }
    }
}

fn try_bind() -> std::result::Result<Pdfium, String> {
    // 1. Explicit override: $PDFIUM_LIBRARY_PATH.
    if let Ok(path) = env::var(PDFIUM_LIBRARY_PATH_ENV) {
        return Pdfium::bind_to_library(&path).map(Pdfium::new).map_err(|error| {
            format!("failed to load pdfium from {PDFIUM_LIBRARY_PATH_ENV}={path}: {error}")
        });
    }

    // 2-4. Vendored copies: next to the executable first (installed apps),
    // then the working directory (developer layout). The executable-relative
    // lookup matters: shortcuts and file associations don't control the
    // working directory.
    for candidate in local_candidates() {
        if candidate.is_file() {
            if let Ok(bindings) = Pdfium::bind_to_library(&candidate) {
                return Ok(Pdfium::new(bindings));
            }
            // Fall through to the next candidate if this one failed to load.
        }
    }

    // 5. Whatever the OS can find.
    Pdfium::bind_to_system_library().map(Pdfium::new).map_err(|error| {
        format!(
            "could not load the pdfium library; set ${PDFIUM_LIBRARY_PATH_ENV}, drop one into \
             ./{PDFIUM_LOCAL_DIR}/, or install it system-wide: {error}"
        )
    })
}

/// Candidate vendored library paths, in lookup order.
fn local_candidates() -> Vec<PathBuf> {
    let library = Pdfium::pdfium_platform_library_name();
    let mut candidates = Vec::new();

    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(PDFIUM_LOCAL_DIR).join(&library));
            candidates.push(dir.join(&library));
        }
    }
    candidates.push(PathBuf::from(PDFIUM_LOCAL_DIR).join(library));
    candidates
}
