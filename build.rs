//! Build script.
//!
//! Two jobs:
//!
//! 1. **Version** — APV follows a git-derived scheme:
//!    `[latest major tag].[merge commits since it].[commits since it]`.
//!    Only major releases are tagged (`v1`, `v2`, …); everything in between
//!    is numbered automatically, so the tag itself is the whole manual step.
//!    The result is baked into the binary as `APV_VERSION` (see
//!    `update::current_version`).
//!
//! 2. **Icon** — embed `assets/apv.ico` into Windows executables. Windows
//!    takes a binary's taskbar and Explorer icon from an embedded resource
//!    section, so this compiles the icon into anything built on a Windows
//!    host. The check is a runtime `cfg!` (not `#[cfg]`) so the dependency
//!    is referenced on every host; only the Windows-host branch invokes the
//!    resource compiler, which ships with the Windows toolchain.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/apv.ico");
    println!("cargo:rustc-env=APV_VERSION={}", compute_version());

    // Best effort: rebuild when the branch tip or tags move, so local builds
    // pick up new counts (CI checkouts are fresh and always correct).
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs/heads/main");
    println!("cargo:rerun-if-changed=.git/refs/tags");
    println!("cargo:rerun-if-changed=.git/packed-refs");

    if cfg!(windows) {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/apv.ico");
        res.compile()
            .expect("failed to embed the Windows icon resource");
    }
}

/// `[major].[merges since major tag].[commits since major tag]`.
///
/// With no major tag yet, counts run from the root commit and the major is 0.
fn compute_version() -> String {
    let major_tag = latest_major_tag();
    let (major, range) = match &major_tag {
        Some(tag) => (
            tag.trim_start_matches('v').to_string(),
            format!("{tag}..HEAD"),
        ),
        None => ("0".to_string(), "HEAD".to_string()),
    };

    let merges = git_count(&["rev-list", "--count", "--merges", &range]);
    let commits = git_count(&["rev-list", "--count", &range]);
    format!("{major}.{merges}.{commits}")
}

/// The highest `v<N>` tag, if any (only major releases are tagged).
fn latest_major_tag() -> Option<String> {
    let output = git(&["tag", "--list", "v*"])?;
    let mut tags: Vec<(u64, String)> = output
        .lines()
        .filter_map(|line| {
            let tag = line.trim();
            let number = tag.strip_prefix('v')?.parse::<u64>().ok()?;
            Some((number, tag.to_string()))
        })
        .collect();
    tags.sort();
    tags.pop().map(|(_, tag)| tag)
}

fn git_count(args: &[&str]) -> u64 {
    git(args)
        .and_then(|out| out.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn git(args: &[&str]) -> Option<String> {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").ok()?;
    let output = Command::new("git")
        .args(args)
        .current_dir(manifest_dir)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
