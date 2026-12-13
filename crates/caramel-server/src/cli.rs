//! Lightweight CLI argument parser for the `caramel` server binary.

use std::path::PathBuf;

use caramel_core::CaramelConfig;
use thiserror::Error;

/// Help text printed when `--help` or `-h` is passed.
pub const USAGE: &str = "\
Caramel Media Server — lightweight, zero-telemetry Direct Play media server

USAGE:
    caramel [OPTIONS]

OPTIONS:
    --tray                  Run with macOS menu bar / system tray icon (desktop builds)
    -p, --port <PORT>       Override HTTP listen port (default: 8096)
    -c, --config <PATH>     Path to TOML configuration file (or set CARAMEL_CONFIG)
    --video-chip            Look for a video chip that can encode H.264 (NVIDIA, Intel, AMD,
                            Apple), print what was found and exit
    -V, --version           Print version information and exit
    -h, --help              Print help information and exit
";

/// Errors returned while parsing CLI arguments.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CliError {
    /// A flag requiring a value was given without one.
    #[error("missing value for argument '{0}'")]
    MissingValue(&'static str),

    /// `--port` could not be parsed as a valid non-zero TCP port.
    #[error("invalid port '{0}': expected an integer between 1 and 65535")]
    InvalidPort(String),

    /// An unrecognized CLI flag or positional argument was passed.
    #[error("unknown argument '{0}' (run with --help for usage)")]
    UnknownArgument(String),
}

/// Parsed command-line options for `caramel`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CliArgs {
    /// Launch with native macOS menu bar / Windows system tray UI.
    pub tray: bool,
    /// Optional TCP port override applied on top of config / env.
    pub port: Option<u16>,
    /// Optional path to a TOML configuration file.
    pub config: Option<PathBuf>,
    /// Print version string and exit cleanly.
    pub show_version: bool,
    /// Look for a hardware H.264 encoder, print the result and exit.
    pub video_chip: bool,
    /// Print usage text and exit cleanly.
    pub show_help: bool,
}

impl CliArgs {
    /// Parse CLI options from the current process arguments and `CARAMEL_CONFIG` env var.
    pub fn parse_env() -> Result<Self, CliError> {
        let env_config = std::env::var("CARAMEL_CONFIG").ok();
        Self::parse_from(std::env::args().skip(1), env_config)
    }

    /// Parse CLI options from an arbitrary iterator and optional `CARAMEL_CONFIG` fallback.
    pub fn parse_from<I, S>(args: I, env_config: Option<String>) -> Result<Self, CliError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut parsed = Self::default();
        let mut iter = args.into_iter().map(Into::into);

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--tray" => parsed.tray = true,
                // Older macOS versions pass a process serial number to apps opened from the Finder.
                psn if psn.starts_with("-psn_") => {}
                "--version" | "-V" => parsed.show_version = true,
                "--video-chip" => parsed.video_chip = true,
                "--help" | "-h" => parsed.show_help = true,
                "--config" | "-c" => {
                    let value = iter.next().ok_or(CliError::MissingValue("--config"))?;
                    if value.trim().is_empty() {
                        return Err(CliError::MissingValue("--config"));
                    }
                    parsed.config = Some(PathBuf::from(value));
                }
                "--port" | "-p" => {
                    let value = iter.next().ok_or(CliError::MissingValue("--port"))?;
                    parsed.port = Some(parse_port(&value)?);
                }
                _ => {
                    if let Some(value) = arg.strip_prefix("--config=") {
                        if value.trim().is_empty() {
                            return Err(CliError::MissingValue("--config"));
                        }
                        parsed.config = Some(PathBuf::from(value));
                    } else if let Some(value) = arg.strip_prefix("--port=") {
                        parsed.port = Some(parse_port(value)?);
                    } else {
                        return Err(CliError::UnknownArgument(arg));
                    }
                }
            }
        }

        if parsed.config.is_none() {
            parsed.config = env_config
                .filter(|v| !v.trim().is_empty())
                .map(PathBuf::from);
        }

        Ok(parsed)
    }

    /// Apply CLI overrides (such as `--port`) to a loaded [`CaramelConfig`].
    pub fn apply_to_config(&self, config: &mut CaramelConfig) {
        if let Some(port) = self.port {
            config.listen_addr.set_port(port);
        }
    }
}

/// The text `--video-chip` prints for `report`.
#[must_use]
pub fn format_video_chip(
    report: &caramel_streamer::remux::video_transcode::VideoChipReport,
) -> String {
    let mut text = match report.backend {
        Some(backend) if report.in_use => {
            format!("Video chip found: {backend}. Video conversions use it.\n")
        }
        Some(backend) if report.on_by_default => format!(
            "Video chip found: {backend}. CARAMEL_TRANSCODE_HW turns it off: video conversions run on the processor.\n"
        ),
        Some(backend) => format!(
            "Video chip found: {backend}. This backend is experimental: set CARAMEL_TRANSCODE_HW=1 to convert video with it.\n"
        ),
        None => "No usable video chip: video conversions run on the processor.\n".to_owned(),
    };
    for failure in &report.failures {
        text.push_str("  not usable - ");
        text.push_str(failure);
        text.push('\n');
    }
    text
}

/// Format the version banner printed by `--version`.
#[must_use]
pub fn format_version() -> String {
    format!("caramel {}", env!("CARGO_PKG_VERSION"))
}

fn parse_port(raw: &str) -> Result<u16, CliError> {
    let port: u16 = raw
        .parse()
        .map_err(|_| CliError::InvalidPort(raw.to_owned()))?;
    if port == 0 {
        return Err(CliError::InvalidPort(raw.to_owned()));
    }
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_chip_flag_is_parsed() {
        let args = CliArgs::parse_from(["--video-chip"], None).expect("parse");
        assert!(args.video_chip);
        assert!(USAGE.contains("--video-chip"));
    }

    #[test]
    fn video_chip_report_says_what_was_found_and_what_to_do() {
        use caramel_streamer::remux::video_transcode::VideoChipReport;
        let proven = format_video_chip(&VideoChipReport {
            backend: Some("VideoToolbox"),
            on_by_default: true,
            in_use: true,
            failures: Vec::new(),
        });
        let turned_off = format_video_chip(&VideoChipReport {
            backend: Some("VideoToolbox"),
            on_by_default: true,
            in_use: false,
            failures: Vec::new(),
        });
        assert!(turned_off.contains("CARAMEL_TRANSCODE_HW turns it off"));
        let turned_on = format_video_chip(&VideoChipReport {
            backend: Some("NVENC"),
            on_by_default: false,
            in_use: true,
            failures: Vec::new(),
        });
        assert_eq!(
            turned_on,
            "Video chip found: NVENC. Video conversions use it.\n"
        );
        assert_eq!(
            proven,
            "Video chip found: VideoToolbox. Video conversions use it.\n"
        );
        let experimental = format_video_chip(&VideoChipReport {
            backend: Some("VA-API"),
            on_by_default: false,
            in_use: false,
            failures: vec!["NVENC: driver missing".to_owned()],
        });
        assert!(experimental.starts_with("Video chip found: VA-API. This backend is experimental"));
        assert!(experimental.contains("CARAMEL_TRANSCODE_HW=1"));
        assert!(experimental.ends_with("  not usable - NVENC: driver missing\n"));
        let none = format_video_chip(&VideoChipReport {
            backend: None,
            on_by_default: false,
            in_use: false,
            failures: vec!["VA-API: no render node".to_owned()],
        });
        assert!(none.starts_with("No usable video chip"));
        assert!(none.ends_with("  not usable - VA-API: no render node\n"));
    }

    #[test]
    fn ignores_finder_process_serial_number() {
        let args = CliArgs::parse_from(["-psn_0_12345"], None).expect("parse psn");
        assert!(!args.tray);
    }

    #[test]
    fn parses_empty_args_with_defaults() {
        let args = CliArgs::parse_from(Vec::<&str>::new(), None).expect("parse empty");
        assert!(!args.tray);
        assert_eq!(args.port, None);
        assert_eq!(args.config, None);
        assert!(!args.show_version);
        assert!(!args.show_help);
    }

    #[test]
    fn parses_tray_port_and_config_flags() {
        let args = CliArgs::parse_from(
            ["--tray", "--port", "9090", "--config", "/etc/caramel.toml"],
            None,
        )
        .expect("parse flags");

        assert!(args.tray);
        assert_eq!(args.port, Some(9090));
        assert_eq!(args.config, Some(PathBuf::from("/etc/caramel.toml")));
    }

    #[test]
    fn parses_equals_and_short_flags() {
        let args = CliArgs::parse_from(["-p", "8123", "--config=/tmp/c.toml", "-V"], None)
            .expect("parse short & equals");

        assert_eq!(args.port, Some(8123));
        assert_eq!(args.config, Some(PathBuf::from("/tmp/c.toml")));
        assert!(args.show_version);
    }

    #[test]
    fn parses_port_equals_syntax_and_falls_back_to_env_config() {
        let args = CliArgs::parse_from(["--port=7777"], Some("/var/caramel.toml".to_owned()))
            .expect("parse port equals");

        assert_eq!(args.port, Some(7777));
        assert_eq!(args.config, Some(PathBuf::from("/var/caramel.toml")));
    }

    #[test]
    fn explicit_config_overrides_env_config() {
        let args = CliArgs::parse_from(
            ["-c", "/override.toml"],
            Some("/env/caramel.toml".to_owned()),
        )
        .expect("parse override");

        assert_eq!(args.config, Some(PathBuf::from("/override.toml")));
    }

    #[test]
    fn rejects_invalid_ports_and_unknown_flags() {
        assert_eq!(
            CliArgs::parse_from(["--port", "0"], None),
            Err(CliError::InvalidPort("0".to_owned()))
        );
        assert_eq!(
            CliArgs::parse_from(["--port=abc"], None),
            Err(CliError::InvalidPort("abc".to_owned()))
        );
        assert_eq!(
            CliArgs::parse_from(["--port"], None),
            Err(CliError::MissingValue("--port"))
        );
        assert_eq!(
            CliArgs::parse_from(["--config"], None),
            Err(CliError::MissingValue("--config"))
        );
        assert_eq!(
            CliArgs::parse_from(["--bogus"], None),
            Err(CliError::UnknownArgument("--bogus".to_owned()))
        );
    }

    #[test]
    fn applies_port_override_to_config() {
        let mut config = CaramelConfig::default();
        let args = CliArgs::parse_from(["--port", "8888"], None).expect("parse");
        args.apply_to_config(&mut config);
        assert_eq!(config.listen_addr.port(), 8888);
    }

    #[test]
    fn version_banner_contains_package_version() {
        let v = format_version();
        assert!(v.starts_with("caramel "));
        assert!(v.contains(env!("CARGO_PKG_VERSION")));
    }
}
