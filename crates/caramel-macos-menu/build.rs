//! Compiles `swift/CaramelMenu.swift` into a static library and links it, macOS only.
//!
//! Needs `swiftc`, which ships with the Xcode Command Line Tools that Rust already needs on
//! macOS to link. The Swift runtime is part of macOS (since 10.14.4): nothing is bundled.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=swift/CaramelMenu.swift");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        other => panic!("unsupported macOS architecture: {other:?}"),
    };
    let min_os = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".to_owned());
    let profile_release = env::var("PROFILE").as_deref() == Ok("release");

    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"]);
    let swiftc = xcrun(&["--find", "swiftc"]);
    let lib = out.join("libcaramel_menu_swift.a");

    let mut cmd = Command::new(&swiftc);
    cmd.args([
        "-parse-as-library",
        "-emit-library",
        "-static",
        "-module-name",
        "CaramelMenu",
    ])
    .args(["-target", &format!("{arch}-apple-macos{min_os}")])
    .args(["-sdk", &sdk])
    .arg(if profile_release { "-O" } else { "-Onone" })
    .arg("-o")
    .arg(&lib)
    .arg("swift/CaramelMenu.swift");
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("failed to run swiftc: {e}"));
    assert!(
        status.success(),
        "swiftc failed to compile swift/CaramelMenu.swift"
    );

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=caramel_menu_swift");
    // The Swift objects auto-link swiftCore, AppKit, SwiftUI…: give the linker their paths.
    // Toolchain folder: back-deployment shims (libswiftCompatibility*.a).
    let toolchain_lib = PathBuf::from(&swiftc)
        .parent()
        .and_then(|bin| bin.parent())
        .map(|usr| usr.join("lib/swift/macosx"))
        .expect("swiftc path");
    println!("cargo:rustc-link-search=native={}", toolchain_lib.display());
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
}

fn xcrun(args: &[&str]) -> String {
    let output = Command::new("xcrun")
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("xcrun not found (install the Xcode Command Line Tools): {e}"));
    assert!(output.status.success(), "xcrun {args:?} failed");
    String::from_utf8(output.stdout)
        .expect("xcrun output")
        .trim()
        .to_owned()
}
