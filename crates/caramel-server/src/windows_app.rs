//! Defaults for the installed Windows app (CAR-175).
//!
//! The Windows release (build-windows.yml) is built with `CARAMEL_WINDOWS_APP=1`: build.rs
//! then sets the `caramel_windows_app` cfg, `main.rs` asks for the Windows GUI subsystem (no
//! console window when Caramel starts from the Start menu or at sign-in), and Caramel runs
//! in the notification area with its files in the per-user Windows folder, like
//! `Caramel.app` on macOS ([`crate::macos_app`]). A plain `cargo build` on Windows keeps the
//! console and the `./data` default.
//!
//! The installer puts the program in `%LOCALAPPDATA%\Programs\Caramel`; uninstalling it
//! removes the program and leaves the library (`%LOCALAPPDATA%\Caramel`) in place.
//! Path logic is platform-independent so it can be unit-tested anywhere.

use std::path::Path;

use crate::macos_app::{APP_FOLDER, AppBundleDefaults, LOG_FILENAME};

/// `true` in the Windows app build (`CARAMEL_WINDOWS_APP=1`, tray feature, Windows target).
pub const IS_WINDOWS_APP: bool = cfg!(caramel_windows_app);

/// Per-user folders of the Windows app, given `%LOCALAPPDATA%`:
/// `<LocalAppData>\Caramel` for the data, `<LocalAppData>\Caramel\Logs\caramel.log`.
#[must_use]
pub fn defaults_for_local_app_data(local_app_data: &Path) -> AppBundleDefaults {
    let root = local_app_data.join(APP_FOLDER);
    AppBundleDefaults {
        log_file: root.join("Logs").join(LOG_FILENAME),
        data_dir: root,
    }
}

/// Defaults for the running process, or `None` when it is not the Windows app build or
/// `%LOCALAPPDATA%` is unknown.
#[must_use]
pub fn current_windows_app_defaults() -> Option<AppBundleDefaults> {
    if !IS_WINDOWS_APP {
        return None;
    }
    let dir = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(defaults_for_local_app_data(Path::new(&dir)))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn builds_the_per_user_windows_folders() {
        let d = defaults_for_local_app_data(Path::new("C:/Users/jane/AppData/Local"));
        assert_eq!(
            d.data_dir,
            PathBuf::from("C:/Users/jane/AppData/Local").join("Caramel")
        );
        assert_eq!(
            d.log_file,
            PathBuf::from("C:/Users/jane/AppData/Local")
                .join("Caramel")
                .join("Logs")
                .join("caramel.log")
        );
    }

    #[test]
    fn a_plain_build_is_not_the_windows_app() {
        // Tests are never built with CARAMEL_WINDOWS_APP=1.
        const { assert!(!IS_WINDOWS_APP) };
        assert_eq!(current_windows_app_defaults(), None);
    }
}
