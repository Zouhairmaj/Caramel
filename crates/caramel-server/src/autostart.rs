//! macOS LaunchAgent (`~/Library/LaunchAgents/video.caramel.server.plist`) helper.
//!
//! Plist XML rendering and filesystem helpers with an explicit `home` directory are
//! platform-independent so they can be unit-tested on Linux, macOS, and Windows.

use std::path::{Path, PathBuf};

use thiserror::Error;

/// LaunchAgent bundle label for Caramel Media Server on macOS.
pub const LAUNCH_AGENT_LABEL: &str = "video.caramel.server";

/// Filename written inside `~/Library/LaunchAgents/`.
pub const LAUNCH_AGENT_FILENAME: &str = "video.caramel.server.plist";

/// Errors returned while installing or removing the LaunchAgent plist.
#[derive(Debug, Error)]
pub enum AutostartError {
    /// `$HOME` could not be resolved from the process environment.
    #[error("unable to resolve user home directory ($HOME is unset)")]
    MissingHomeDirectory,

    /// Filesystem I/O failed while writing or removing the LaunchAgent plist.
    #[error("LaunchAgent I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Resolve the LaunchAgent plist path for a given home directory.
#[must_use]
pub fn launch_agent_path_for_home(home: &Path) -> PathBuf {
    home.join("Library")
        .join("LaunchAgents")
        .join(LAUNCH_AGENT_FILENAME)
}

/// Resolve `~/Library/LaunchAgents/video.caramel.server.plist` using `$HOME`.
#[must_use]
pub fn launch_agent_path() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| launch_agent_path_for_home(Path::new(&home)))
}

/// Render a valid macOS `launchd` Property List XML document that starts `caramel --tray`
/// automatically at user login (`RunAtLoad`).
#[must_use]
pub fn render_launch_agent_plist(
    executable: &Path,
    config_path: Option<&Path>,
    port: Option<u16>,
) -> String {
    let mut args = vec![
        executable.to_string_lossy().into_owned(),
        "--tray".to_owned(),
    ];

    if let Some(cfg) = config_path {
        args.push("--config".to_owned());
        args.push(cfg.to_string_lossy().into_owned());
    }

    if let Some(port) = port {
        args.push("--port".to_owned());
        args.push(port.to_string());
    }

    let mut program_args_xml = String::new();
    for arg in &args {
        program_args_xml.push_str("        <string>");
        program_args_xml.push_str(&escape_xml(arg));
        program_args_xml.push_str("</string>\n");
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
{program_args_xml}    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#
    )
}

/// Check whether the LaunchAgent plist currently exists inside `home`.
#[must_use]
pub fn is_enabled_in(home: &Path) -> bool {
    launch_agent_path_for_home(home).exists()
}

/// Check whether the LaunchAgent plist currently exists in `$HOME/Library/LaunchAgents`.
#[must_use]
pub fn is_enabled() -> bool {
    launch_agent_path().is_some_and(|path| path.exists())
}

/// Write the LaunchAgent plist into `<home>/Library/LaunchAgents/video.caramel.server.plist`.
pub fn enable_in(
    home: &Path,
    executable: &Path,
    config_path: Option<&Path>,
    port: Option<u16>,
) -> Result<PathBuf, AutostartError> {
    let plist_path = launch_agent_path_for_home(home);
    if let Some(parent) = plist_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let content = render_launch_agent_plist(executable, config_path, port);
    std::fs::write(&plist_path, content)?;
    Ok(plist_path)
}

/// Remove the LaunchAgent plist from `<home>/Library/LaunchAgents/` if present.
/// Returns `Ok(true)` if a file was removed, or `Ok(false)` if it did not exist.
pub fn disable_in(home: &Path) -> Result<bool, AutostartError> {
    let plist_path = launch_agent_path_for_home(home);
    match std::fs::remove_file(&plist_path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(AutostartError::Io(err)),
    }
}

/// Install the LaunchAgent plist for the current user (`$HOME`).
pub fn enable(
    executable: &Path,
    config_path: Option<&Path>,
    port: Option<u16>,
) -> Result<PathBuf, AutostartError> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or(AutostartError::MissingHomeDirectory)?;
    enable_in(Path::new(&home), executable, config_path, port)
}

/// Remove the LaunchAgent plist for the current user (`$HOME`).
pub fn disable() -> Result<bool, AutostartError> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or(AutostartError::MissingHomeDirectory)?;
    disable_in(Path::new(&home))
}

/// Enable or disable Launch at Login for the current user, returning the new enabled state.
pub fn set_enabled(
    enabled: bool,
    executable: &Path,
    config_path: Option<&Path>,
    port: Option<u16>,
) -> Result<bool, AutostartError> {
    if enabled {
        enable(executable, config_path, port)?;
        Ok(true)
    } else {
        disable()?;
        Ok(false)
    }
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn renders_valid_launch_agent_plist_with_defaults() {
        let xml = render_launch_agent_plist(Path::new("/usr/local/bin/caramel"), None, None);

        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<key>Label</key>"));
        assert!(xml.contains("<string>video.caramel.server</string>"));
        assert!(xml.contains("<string>/usr/local/bin/caramel</string>"));
        assert!(xml.contains("<string>--tray</string>"));
        assert!(xml.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(!xml.contains("--config"));
        assert!(!xml.contains("--port"));
    }

    #[test]
    fn renders_optional_config_and_port_with_xml_escaping() {
        let xml = render_launch_agent_plist(
            Path::new("/Applications/Caramel & Co/caramel"),
            Some(Path::new("/Users/me/caramel's <cfg>.toml")),
            Some(9096),
        );

        assert!(xml.contains("<string>/Applications/Caramel &amp; Co/caramel</string>"));
        assert!(xml.contains("<string>--config</string>"));
        assert!(xml.contains("<string>/Users/me/caramel&apos;s &lt;cfg&gt;.toml</string>"));
        assert!(xml.contains("<string>--port</string>"));
        assert!(xml.contains("<string>9096</string>"));
    }

    #[test]
    fn install_check_and_remove_round_trip() {
        let tmp = TempDir::new().expect("temp dir");
        assert!(!is_enabled_in(tmp.path()));

        let written = enable_in(
            tmp.path(),
            Path::new("/opt/caramel/bin/caramel"),
            None,
            Some(8096),
        )
        .expect("enable launch agent");

        assert_eq!(
            written,
            tmp.path()
                .join("Library")
                .join("LaunchAgents")
                .join("video.caramel.server.plist")
        );
        assert!(is_enabled_in(tmp.path()));

        let content = std::fs::read_to_string(&written).expect("read plist");
        assert!(content.contains("video.caramel.server"));
        assert!(content.contains("--tray"));

        assert!(disable_in(tmp.path()).expect("disable first time"));
        assert!(!is_enabled_in(tmp.path()));
        assert!(!disable_in(tmp.path()).expect("disable idempotent"));
    }
}
