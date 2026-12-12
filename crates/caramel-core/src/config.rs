//! Server configuration loaded from optional TOML file and `CARAMEL_*` environment variables.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CaramelError, CaramelResult};

/// Default HTTP listen port for Caramel Media Server.
pub const DEFAULT_LISTEN_PORT: u16 = 8096;

/// Default SQLite database filename inside `data_dir`.
pub const DEFAULT_DB_FILENAME: &str = "caramel.db";

/// Default log level filter.
pub const DEFAULT_LOG_LEVEL: &str = "info";

/// Default size (in MiB) at which the log file is rotated.
pub const DEFAULT_LOG_MAX_SIZE_MB: u64 = 10;

/// Runtime configuration for Caramel Media Server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaramelConfig {
    /// Socket address the HTTP server binds to (default `0.0.0.0:8096`).
    pub listen_addr: SocketAddr,
    /// Directory used to store persistent data (SQLite DB, artwork cache, etc.).
    pub data_dir: PathBuf,
    /// SQLite connection URL (default `sqlite://<data_dir>/caramel.db`).
    pub database_url: String,
    /// Tracing log level filter (default `info`).
    pub log_level: String,
    /// Optional log file. When set, logs go to this file (rotated by size) instead of stdout.
    pub log_file: Option<PathBuf>,
    /// Size in MiB at which the log file is rotated (default 10).
    pub log_max_size_mb: u64,
}

#[derive(Debug, Default, Deserialize)]
struct PartialConfig {
    listen_addr: Option<SocketAddr>,
    data_dir: Option<PathBuf>,
    database_url: Option<String>,
    log_level: Option<String>,
    log_file: Option<PathBuf>,
    log_max_size_mb: Option<u64>,
}

impl Default for CaramelConfig {
    fn default() -> Self {
        let data_dir = PathBuf::from("./data");
        let database_url = default_database_url(&data_dir);
        Self {
            listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), DEFAULT_LISTEN_PORT),
            data_dir,
            database_url,
            log_level: DEFAULT_LOG_LEVEL.to_owned(),
            log_file: None,
            log_max_size_mb: DEFAULT_LOG_MAX_SIZE_MB,
        }
    }
}

impl CaramelConfig {
    /// Load configuration from an optional TOML file, overridden by `CARAMEL_*` environment variables.
    pub fn load(config_path: Option<&Path>) -> CaramelResult<Self> {
        Self::load_with_env(config_path, |key| std::env::var(key).ok())
    }

    /// Load configuration using a caller-supplied environment lookup function.
    ///
    /// Precedence (lowest to highest):
    /// 1. Built-in defaults
    /// 2. Optional TOML config file
    /// 3. `CARAMEL_*` environment variables
    pub fn load_with_env<F>(config_path: Option<&Path>, get_env: F) -> CaramelResult<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        Self::load_with_base(config_path, None, get_env)
    }

    /// Like [`CaramelConfig::load`], but with `data_dir` as the built-in default data
    /// directory instead of `./data` (used by Caramel.app, which Finder starts in `/`).
    /// A config file or `CARAMEL_DATA_DIR` / `CARAMEL_DATABASE_URL` still win, even when
    /// they name `./data` explicitly.
    pub fn load_with_default_data_dir(
        config_path: Option<&Path>,
        data_dir: PathBuf,
    ) -> CaramelResult<Self> {
        Self::load_with_base(config_path, Some(data_dir), |key| std::env::var(key).ok())
    }

    fn load_with_base<F>(
        config_path: Option<&Path>,
        default_data_dir: Option<PathBuf>,
        get_env: F,
    ) -> CaramelResult<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut config = Self::default();
        if let Some(dir) = default_data_dir {
            config.database_url = default_database_url(&dir);
            config.data_dir = dir;
        }
        let mut explicit_database_url = false;

        if let Some(path) = config_path {
            let raw = std::fs::read_to_string(path).map_err(|err| {
                CaramelError::Config(format!(
                    "failed to read config file {}: {err}",
                    path.display()
                ))
            })?;
            let partial: PartialConfig = toml::from_str(&raw).map_err(|err| {
                CaramelError::Config(format!(
                    "failed to parse TOML config {}: {err}",
                    path.display()
                ))
            })?;

            if let Some(addr) = partial.listen_addr {
                config.listen_addr = addr;
            }
            if let Some(dir) = partial.data_dir {
                config.data_dir = dir;
            }
            if let Some(url) = partial.database_url {
                config.database_url = url;
                explicit_database_url = true;
            }
            if let Some(level) = partial.log_level {
                config.log_level = level;
            }
            if let Some(file) = partial.log_file {
                config.log_file = Some(file);
            }
            if let Some(size) = partial.log_max_size_mb {
                config.log_max_size_mb = size;
            }
        }

        if let Some(raw_addr) = get_env("CARAMEL_LISTEN_ADDR").filter(|v| !v.trim().is_empty()) {
            config.listen_addr = raw_addr.parse::<SocketAddr>().map_err(|err| {
                CaramelError::Config(format!("invalid CARAMEL_LISTEN_ADDR '{raw_addr}': {err}"))
            })?;
        }

        if let Some(raw_dir) = get_env("CARAMEL_DATA_DIR").filter(|v| !v.trim().is_empty()) {
            config.data_dir = PathBuf::from(raw_dir);
        }

        if let Some(raw_url) = get_env("CARAMEL_DATABASE_URL").filter(|v| !v.trim().is_empty()) {
            config.database_url = raw_url;
            explicit_database_url = true;
        }

        if let Some(raw_level) = get_env("CARAMEL_LOG_LEVEL").filter(|v| !v.trim().is_empty()) {
            config.log_level = raw_level;
        }

        if let Some(raw_file) = get_env("CARAMEL_LOG_FILE").filter(|v| !v.trim().is_empty()) {
            config.log_file = Some(PathBuf::from(raw_file));
        }

        if let Some(raw_size) = get_env("CARAMEL_LOG_MAX_SIZE_MB").filter(|v| !v.trim().is_empty())
        {
            config.log_max_size_mb = raw_size.trim().parse::<u64>().map_err(|err| {
                CaramelError::Config(format!(
                    "invalid CARAMEL_LOG_MAX_SIZE_MB '{raw_size}': {err}"
                ))
            })?;
        }

        if !explicit_database_url {
            config.database_url = default_database_url(&config.data_dir);
        }

        Ok(config)
    }
}

fn default_database_url(data_dir: &Path) -> String {
    let db_path = data_dir.join(DEFAULT_DB_FILENAME);
    format!("sqlite://{}", db_path.display())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;

    use tempfile::NamedTempFile;

    use super::*;

    /// The URL derived from `data_dir`, with the platform's path separator
    /// (`\` on Windows).
    fn derived_url(data_dir: &str) -> String {
        format!(
            "sqlite://{}",
            Path::new(data_dir).join(DEFAULT_DB_FILENAME).display()
        )
    }

    #[test]
    fn default_config_values() {
        let cfg = CaramelConfig::default();
        assert_eq!(cfg.listen_addr.to_string(), "0.0.0.0:8096");
        assert_eq!(cfg.data_dir, PathBuf::from("./data"));
        assert_eq!(cfg.database_url, derived_url("./data"));
        assert_eq!(cfg.log_level, "info");
        assert_eq!(cfg.log_file, None);
        assert_eq!(cfg.log_max_size_mb, DEFAULT_LOG_MAX_SIZE_MB);
    }

    #[test]
    fn bundle_default_data_dir_yields_to_explicit_settings() {
        let library = PathBuf::from("/Users/a/Library/Application Support/Caramel");

        let cfg =
            CaramelConfig::load_with_base(None, Some(library.clone()), |_| None).expect("load");
        assert_eq!(cfg.data_dir, library);
        assert_eq!(
            cfg.database_url,
            derived_url("/Users/a/Library/Application Support/Caramel")
        );

        // An explicit `./data` is kept, even though it equals the plain default.
        let env = HashMap::from([("CARAMEL_DATA_DIR", "./data".to_owned())]);
        let cfg =
            CaramelConfig::load_with_base(None, Some(library.clone()), |k| env.get(k).cloned())
                .expect("load");
        assert_eq!(cfg.data_dir, PathBuf::from("./data"));
        assert_eq!(cfg.database_url, derived_url("./data"));

        // Same for an explicit database URL equal to the plain default.
        let env = HashMap::from([(
            "CARAMEL_DATABASE_URL",
            "sqlite://./data/caramel.db".to_owned(),
        )]);
        let cfg =
            CaramelConfig::load_with_base(None, Some(library.clone()), |k| env.get(k).cloned())
                .expect("load");
        assert_eq!(cfg.data_dir, library);
        assert_eq!(cfg.database_url, "sqlite://./data/caramel.db");
    }

    #[test]
    fn log_file_from_env() {
        let env = HashMap::from([
            (
                "CARAMEL_LOG_FILE",
                "/var/packages/Caramel/var/caramel.log".to_owned(),
            ),
            ("CARAMEL_LOG_MAX_SIZE_MB", "5".to_owned()),
        ]);
        let cfg = CaramelConfig::load_with_env(None, |k| env.get(k).cloned()).expect("load config");
        assert_eq!(
            cfg.log_file,
            Some(PathBuf::from("/var/packages/Caramel/var/caramel.log"))
        );
        assert_eq!(cfg.log_max_size_mb, 5);
    }

    #[test]
    fn rejects_invalid_log_size_env() {
        let env = HashMap::from([("CARAMEL_LOG_MAX_SIZE_MB", "ten".to_owned())]);
        let err = CaramelConfig::load_with_env(None, |k| env.get(k).cloned())
            .expect_err("should fail on invalid log size");
        assert!(matches!(err, CaramelError::Config(_)));
    }

    #[test]
    fn loads_toml_and_applies_env_overrides() {
        let mut file = NamedTempFile::new().expect("create temp toml");
        writeln!(
            file,
            r#"
listen_addr = "127.0.0.1:9000"
data_dir = "/var/lib/caramel"
log_level = "debug"
"#
        )
        .expect("write temp toml");

        let env = HashMap::from([
            ("CARAMEL_LISTEN_ADDR", "0.0.0.0:8080".to_owned()),
            ("CARAMEL_LOG_LEVEL", "warn".to_owned()),
        ]);

        let cfg = CaramelConfig::load_with_env(Some(file.path()), |k| env.get(k).cloned())
            .expect("load config");

        assert_eq!(cfg.listen_addr.to_string(), "0.0.0.0:8080");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/caramel"));
        assert_eq!(cfg.database_url, derived_url("/var/lib/caramel"));
        assert_eq!(cfg.log_level, "warn");
    }

    #[test]
    fn env_database_url_overrides_derived_path() {
        let env = HashMap::from([
            ("CARAMEL_DATA_DIR", "/tmp/caramel-data".to_owned()),
            ("CARAMEL_DATABASE_URL", "sqlite::memory:".to_owned()),
        ]);

        let cfg = CaramelConfig::load_with_env(None, |k| env.get(k).cloned()).expect("load config");

        assert_eq!(cfg.data_dir, PathBuf::from("/tmp/caramel-data"));
        assert_eq!(cfg.database_url, "sqlite::memory:");
    }

    #[test]
    fn rejects_invalid_listen_addr_env() {
        let env = HashMap::from([("CARAMEL_LISTEN_ADDR", "not-a-socket-addr".to_owned())]);
        let err = CaramelConfig::load_with_env(None, |k| env.get(k).cloned())
            .expect_err("should fail on invalid listen_addr");
        assert!(matches!(err, CaramelError::Config(_)));
    }
}
