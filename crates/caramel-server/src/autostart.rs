//! Launch at Login / « Start with Windows ».
//!
//! - macOS: a LaunchAgent (`~/Library/LaunchAgents/video.caramel.server.plist`).
//! - Windows: the `Caramel` value of the per-user `Run` key
//!   (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`), the same value the installer
//!   writes when « Start Caramel when I sign in » is ticked (packaging/windows/caramel.iss),
//!   so the switch in the panel and the installer agree. Read and written with `reg.exe`.
//!
//! Plist XML rendering, the Windows command line and filesystem helpers with an explicit
//! `home` directory are platform-independent so they can be unit-tested on every OS.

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

    /// `reg.exe` refused to write or delete the `Run` value (Windows).
    #[error("could not change the Windows Run key: {0}")]
    Registry(String),
}

/// Per-user key whose values Windows starts at sign-in.
pub const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Name of Caramel's value under [`WINDOWS_RUN_KEY`] (also written by the installer).
pub const WINDOWS_RUN_VALUE: &str = "Caramel";

/// The command line Windows runs at sign-in: `"<exe>" --tray [--config "<file>"] [--port N]`.
/// Paths are always quoted (Windows paths cannot contain `"`).
#[must_use]
pub fn render_windows_run_command(
    executable: &Path,
    config_path: Option<&Path>,
    port: Option<u16>,
) -> String {
    use std::fmt::Write as _;
    let mut line = format!("\"{}\" --tray", executable.display());
    // Writing into a String cannot fail.
    if let Some(cfg) = config_path {
        let _ = write!(line, " --config \"{}\"", cfg.display());
    }
    if let Some(port) = port {
        let _ = write!(line, " --port {port}");
    }
    line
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

/// Whether Caramel starts at login: the LaunchAgent plist on macOS, the `Run` value on
/// Windows.
#[must_use]
pub fn is_enabled() -> bool {
    if cfg!(target_os = "windows") {
        return windows_run::is_enabled();
    }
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
    // Started at login from another folder (System32, `/`): a relative --config would not
    // be found there.
    let absolute_config =
        config_path.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    let config_path = absolute_config.as_deref();
    if cfg!(target_os = "windows") {
        if enabled {
            windows_run::enable(&render_windows_run_command(executable, config_path, port))?;
        } else {
            windows_run::disable()?;
        }
        return Ok(windows_run::is_enabled());
    }
    if enabled {
        enable(executable, config_path, port)?;
        Ok(true)
    } else {
        disable()?;
        Ok(false)
    }
}

/// The `Run` value, through `reg.exe` (no console window flashes: [`crate::tray::no_console`]).
mod windows_run {
    use std::process::{Command, Stdio};

    use super::{AutostartError, WINDOWS_RUN_KEY, WINDOWS_RUN_VALUE};

    fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
        let mut cmd = Command::new("reg");
        crate::tray::no_console(&mut cmd);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
    }

    /// Run `reg.exe` and turn a refusal into an error carrying its message.
    fn reg_change(args: &[&str]) -> Result<(), AutostartError> {
        let out = reg(args)?;
        if out.status.success() {
            Ok(())
        } else {
            Err(AutostartError::Registry(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ))
        }
    }

    pub(super) fn is_enabled() -> bool {
        reg(&["query", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE])
            .is_ok_and(|out| out.status.success())
    }

    pub(super) fn enable(command_line: &str) -> Result<(), AutostartError> {
        reg_change(&[
            "add",
            WINDOWS_RUN_KEY,
            "/v",
            WINDOWS_RUN_VALUE,
            "/t",
            "REG_SZ",
            "/d",
            command_line,
            "/f",
        ])
    }

    pub(super) fn disable() -> Result<(), AutostartError> {
        if !is_enabled() {
            return Ok(());
        }
        reg_change(&["delete", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE, "/f"])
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
    fn windows_run_command_quotes_every_path() {
        assert_eq!(
            render_windows_run_command(
                Path::new(r"C:\Users\Jane Doe\AppData\Local\Programs\Caramel\caramel.exe"),
                None,
                None
            ),
            r#""C:\Users\Jane Doe\AppData\Local\Programs\Caramel\caramel.exe" --tray"#
        );
        assert_eq!(
            render_windows_run_command(
                Path::new(r"C:\Caramel\caramel.exe"),
                Some(Path::new(r"D:\My Config\caramel.toml")),
                Some(9096)
            ),
            r#""C:\Caramel\caramel.exe" --tray --config "D:\My Config\caramel.toml" --port 9096"#
        );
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
