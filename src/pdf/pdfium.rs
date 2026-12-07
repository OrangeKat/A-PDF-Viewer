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
//! 2. `./libs/<platform library name>` — vendored next to the app,
//! 3. the system library path.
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

    // 2. Vendored alongside the app: ./libs/libpdfium.so (or platform equivalent).
    let local = PathBuf::from(PDFIUM_LOCAL_DIR).join(Pdfium::pdfium_platform_library_name());
    if local.is_file() {
        if let Ok(bindings) = Pdfium::bind_to_library(&local) {
            return Ok(Pdfium::new(bindings));
        }
        // Fall through to the system library if the vendored file failed to load.
    }

    // 3. Whatever the OS can find.
    Pdfium::bind_to_system_library().map(Pdfium::new).map_err(|error| {
        format!(
            "could not load the pdfium library; set ${PDFIUM_LIBRARY_PATH_ENV}, drop one into \
             ./{PDFIUM_LOCAL_DIR}/, or install it system-wide: {error}"
        )
    })
}
