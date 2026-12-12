//! Ensures `web/dist` exists before `rust-embed` compiles, so bare `cargo test`
//! builds succeed even when Node.js / pnpm has not built the frontend yet.

use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"));
    let dist_dir = manifest_dir.join("../../web/dist");
    let index_html = dist_dir.join("index.html");

    println!("cargo:rerun-if-changed={}", dist_dir.display());

    // macOS menu (crate caramel-macos-menu): the Swift code links Swift Concurrency as
    // `@rpath/libswift_Concurrency.dylib`. Without this rpath it is never loaded and the
    // first SwiftUI switch jumps to a null pointer. It ships with macOS 12+, hence the
    // macOS 12 minimum. Only a binary's own build script can add the rpath.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var_os("CARGO_FEATURE_TRAY").is_some()
    {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,/usr/lib/swift");
    }

    windows_icon(&manifest_dir);
    windows_app();

    if !index_html.exists() {
        fs::create_dir_all(&dist_dir).expect("failed to create placeholder web/dist directory");
        fs::write(
            &index_html,
            r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>Caramel</title>
  </head>
  <body>
    <div id="root">Caramel Web UI has not been built yet. Run `pnpm --dir web build`.</div>
  </body>
</html>
"#,
        )
        .expect("failed to write placeholder web/dist/index.html");
    }
}

/// The installed Windows app (CAR-175): `CARAMEL_WINDOWS_APP=1` on a Windows build with the
/// tray feature sets the `caramel_windows_app` cfg (GUI subsystem, notification area mode,
/// per-user folders: see src/windows_app.rs). Only build-windows.yml sets it.
fn windows_app() {
    println!("cargo::rustc-check-cfg=cfg(caramel_windows_app)");
    println!("cargo:rerun-if-env-changed=CARAMEL_WINDOWS_APP");
    if std::env::var("CARAMEL_WINDOWS_APP").as_deref() == Ok("1")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var_os("CARGO_FEATURE_TRAY").is_some()
    {
        println!("cargo:rustc-cfg=caramel_windows_app");
    }
}

/// Embed the app icon (Explorer, taskbar, Alt+Tab) in caramel.exe.
#[cfg(windows)]
fn windows_icon(manifest_dir: &std::path::Path) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = manifest_dir.join("../../packaging/windows/caramel.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(&ico.to_string_lossy());
    res.compile()
        .expect("failed to embed packaging/windows/caramel.ico in caramel.exe");
}

#[cfg(not(windows))]
fn windows_icon(_manifest_dir: &std::path::Path) {}
