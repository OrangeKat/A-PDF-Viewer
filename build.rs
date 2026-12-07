//! Build script: embed the application icon into Windows executables.
//!
//! Windows takes a binary's taskbar and Explorer icon from an embedded
//! resource section, so this compiles `assets/apv.ico` into anything built
//! on a Windows host. The check is a runtime `cfg!` (not `#[cfg]`) so the
//! dependency is used on every host, including cross-compiles; only the
//! Windows-host branch actually invokes the resource compiler
//! (`rc.exe`/`windres`, which ships with the Windows toolchain).

fn main() {
    println!("cargo:rerun-if-changed=assets/apv.ico");
    if cfg!(windows) {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/apv.ico");
        res.compile()
            .expect("failed to embed the Windows icon resource");
    }
}
