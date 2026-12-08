//! Defaults for Caramel launched as `Caramel.app` (Finder, Launchpad, Homebrew cask).
//!
//! An app opened from the Finder gets no arguments and `/` as working directory, so the
//! server's `./data` default would be unwritable. Inside an app bundle Caramel therefore
//! runs in menu bar mode and keeps its files in the standard per-user macOS folders.
//! Path logic is platform-independent so it can be unit-tested anywhere.

use std::path::{Path, PathBuf};

/// Folder name used under `~/Library/Application Support` and `~/Library/Logs`.
pub const APP_FOLDER: &str = "Caramel";

/// Log file name written under `~/Library/Logs/Caramel/`.
pub const LOG_FILENAME: &str = "caramel.log";

/// Per-user locations used when Caramel runs from an app bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppBundleDefaults {
    /// `~/Library/Application Support/Caramel`: database, artwork cache, secret.
    pub data_dir: PathBuf,
    /// `~/Library/Logs/Caramel/caramel.log`: readable in Console.app.
    pub log_file: PathBuf,
}

/// `true` when `executable` lives in `<Name>.app/Contents/MacOS/`.
#[must_use]
pub fn is_inside_app_bundle(executable: &Path) -> bool {
    let Some(macos_dir) = executable.parent() else {
        return false;
    };
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    let Some(bundle_dir) = contents_dir.parent() else {
        return false;
    };
    macos_dir.file_name().is_some_and(|n| n == "MacOS")
        && contents_dir.file_name().is_some_and(|n| n == "Contents")
        && bundle_dir
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

/// Default folders for an app-bundle launch, given the user's home directory.
#[must_use]
pub fn defaults_for_home(home: &Path) -> AppBundleDefaults {
    let library = home.join("Library");
    AppBundleDefaults {
        data_dir: library.join("Application Support").join(APP_FOLDER),
        log_file: library.join("Logs").join(APP_FOLDER).join(LOG_FILENAME),
    }
}

/// Defaults for the running process, or `None` when it is not a macOS app bundle
/// (plain binary, Synology package, Docker, Linux, Windows) or `$HOME` is unknown.
#[must_use]
pub fn current_app_bundle_defaults() -> Option<AppBundleDefaults> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    if !is_inside_app_bundle(&exe) {
        return None;
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(defaults_for_home(Path::new(&home)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_app_bundle_executables() {
        assert!(is_inside_app_bundle(Path::new(
            "/Applications/Caramel.app/Contents/MacOS/caramel"
        )));
        assert!(is_inside_app_bundle(Path::new(
            "/Users/z/Downloads/Caramel.APP/Contents/MacOS/caramel"
        )));
        assert!(!is_inside_app_bundle(Path::new("/usr/local/bin/caramel")));
        assert!(!is_inside_app_bundle(Path::new(
            "/var/packages/Caramel/target/bin/caramel"
        )));
        assert!(!is_inside_app_bundle(Path::new(
            "/Applications/Caramel/Contents/MacOS/caramel"
        )));
        assert!(!is_inside_app_bundle(Path::new("caramel")));
    }

    #[test]
    fn builds_standard_macos_folders() {
        let d = defaults_for_home(Path::new("/Users/zou"));
        assert_eq!(
            d.data_dir,
            PathBuf::from("/Users/zou/Library/Application Support/Caramel")
        );
        assert_eq!(
            d.log_file,
            PathBuf::from("/Users/zou/Library/Logs/Caramel/caramel.log")
        );
    }
}
