//! Native macOS menu bar menu of Caramel (Kite page « MAC — style macOS 27 »).
//!
//! A real `NSMenu` built in Swift (`swift/CaramelMenu.swift`, compiled and linked by
//! `build.rs`): frame, glass, highlight, keyboard and submenus come from macOS; only the
//! header, the addresses and Now Playing are drawn, as SwiftUI views inside menu items.
//!
//! The Swift side holds no logic. It receives the `PanelState` JSON of caramel-server's
//! `tray_panel.rs` (the same one the Windows web panel draws) and sends back `PanelAction`
//! JSON. This crate is the only place where Caramel needs `unsafe`: the FFI calls
//! below. It is empty on every other OS.
#![cfg(target_os = "macos")]
#![allow(
    unsafe_code,
    reason = "FFI calls into the Swift menu; every unsafe block has a SAFETY comment"
)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// CARAMEL logo drawn in the header (the Kite logo rendered at 3×).
static LOGO_PNG: &[u8] = include_bytes!("../swift/menu-logo.png");

unsafe extern "C" {
    fn caramel_menu_init(
        status_item: *mut c_void,
        logo: *const u8,
        logo_len: usize,
        handler: extern "C" fn(*const c_char),
    );
    fn caramel_menu_update(json: *const c_char);
    fn caramel_menu_show();
    fn caramel_menu_set_spinner(
        rgba: *const u8,
        frame_len: usize,
        count: usize,
        width: u32,
        height: u32,
        interval: f64,
    );
    fn caramel_menu_spin(on: bool);
}

type Handler = Box<dyn Fn(String) + Send>;

static HANDLER: OnceLock<Mutex<Handler>> = OnceLock::new();

extern "C" fn on_action(raw: *const c_char) {
    if raw.is_null() {
        return;
    }
    // SAFETY: Swift passes a NUL-terminated UTF-8 string that lives for the whole call.
    let raw = unsafe { CStr::from_ptr(raw) }
        .to_string_lossy()
        .into_owned();
    if let Some(handler) = HANDLER.get()
        && let Ok(handler) = handler.lock()
    {
        handler(raw);
    }
}

/// Attach the menu to the status item that `tray` created. `on_action` receives each
/// chosen action as `PanelAction` JSON (parse it with `PanelAction::parse`).
/// Main thread only. Returns `false` when the status item is not available.
pub fn init(tray: &tray_icon::TrayIcon, on_action_json: impl Fn(String) + Send + 'static) -> bool {
    let Some(item) = tray.ns_status_item() else {
        return false;
    };
    let _ = HANDLER.set(Mutex::new(Box::new(on_action_json)));
    let ptr: *const _ = &*item;
    // SAFETY: `item` is a live NSStatusItem for the whole call; Swift takes its own strong
    // reference. The logo slice is 'static and Swift copies it.
    unsafe {
        caramel_menu_init(
            ptr.cast_mut().cast::<c_void>(),
            LOGO_PNG.as_ptr(),
            LOGO_PNG.len(),
            on_action,
        );
    }
    true
}

/// Send the current `PanelState` JSON. Cheap: Swift ignores an unchanged state. An open
/// menu updates its drawn rows at once; its native lines are rebuilt when it next opens.
/// Main thread only.
pub fn update(state_json: &str) {
    if let Ok(json) = CString::new(state_json) {
        // SAFETY: valid C string for the duration of the call; Swift copies it.
        unsafe { caramel_menu_update(json.as_ptr()) };
    }
}

/// Open the menu under the icon, like a native menu. Main thread only.
pub fn show() {
    // SAFETY: no arguments; Swift defers the work to the main run loop.
    unsafe { caramel_menu_show() };
}

/// Give the frames of the menu bar's loading ring: raw RGBA, `width` × `height` pixels each,
/// drawn as template images (tinted by macOS for the menu bar). Swift turns them into images
/// once; [`spin`] then only swaps them, one every `interval`. Frames of another size are
/// ignored. Main thread only.
pub fn set_spinner_frames(frames: &[&[u8]], width: u32, height: u32, interval: Duration) {
    let frame_len = width as usize * height as usize * 4;
    if frames.is_empty() || frames.iter().any(|f| f.len() != frame_len) {
        return;
    }
    let all: Vec<u8> = frames.concat();
    // SAFETY: `all` holds `frames.len()` frames of `frame_len` bytes, alive for the call;
    // Swift copies them.
    unsafe {
        caramel_menu_set_spinner(
            all.as_ptr(),
            frame_len,
            frames.len(),
            width,
            height,
            interval.as_secs_f64(),
        );
    }
}

/// Start (`true`) or stop the loading ring in the menu bar, with a timer of the main run
/// loop (macOS does not redraw the menu bar copy of the icon while its menu is open). Stopping
/// leaves the current image: set the next icon through tray-icon. Main thread only.
pub fn spin(on: bool) {
    // SAFETY: plain value; Swift does the work on the main thread it is called on.
    unsafe { caramel_menu_spin(on) };
}
