//! Caramel Media Server CLI & HTTP server entrypoint.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use caramel_core::CaramelConfig;
use caramel_db::Database;
use caramel_scanner::{DEFAULT_DEBOUNCE, LibraryWatcher, scan_library};
use caramel_server::{AppState, auth::load_or_create_secret, build_router};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("caramel-server fatal error: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let boot_start = Instant::now();
    let config_path = parse_config_arg();
    let config = CaramelConfig::load(config_path.as_deref())?;

    init_tracing(&config.log_level);

    std::fs::create_dir_all(&config.data_dir)?;
    let secret = load_or_create_secret(&config.data_dir)?;
    let db = Database::connect(&config.database_url).await?;

    let watcher_handle = if std::env::var("CARAMEL_DISABLE_WATCHER").ok().as_deref() == Some("1") {
        None
    } else {
        match start_library_watcher(db.clone()).await {
            Ok(w) => Some(w),
            Err(err) => {
                warn!(error = %err, "continuing without filesystem library watcher");
                None
            }
        }
    };

    let state = AppState::new(db, secret, watcher_handle);
    let app = build_router(state);

    let listener = TcpListener::bind(config.listen_addr).await?;
    let local_addr = listener.local_addr()?;

    info!(
        version = env!("CARGO_PKG_VERSION"),
        addr = %local_addr,
        boot_ms = boot_start.elapsed().as_millis(),
        "Caramel Media Server ready (zero telemetry, Direct Play enabled)"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    info!("Caramel Media Server shut down cleanly");
    Ok(())
}

fn parse_config_arg() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--config" || arg == "-c" {
            if let Some(path) = args.next() {
                return Some(PathBuf::from(path));
            }
        } else if let Some(path) = arg.strip_prefix("--config=") {
            return Some(PathBuf::from(path));
        }
    }

    std::env::var("CARAMEL_CONFIG")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
}

fn init_tracing(default_level: &str) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("caramel={default_level},tower_http=info")));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

async fn start_library_watcher(
    db: Database,
) -> Result<Arc<Mutex<LibraryWatcher>>, caramel_core::CaramelError> {
    let (mut watcher, mut rx) = LibraryWatcher::new(DEFAULT_DEBOUNCE)?;
    let libraries = db.list_libraries().await?;

    for lib in &libraries {
        if Path::new(&lib.root_path).exists()
            && let Err(err) = watcher.watch_library(lib.id, &lib.root_path)
        {
            warn!(library_id = %lib.id, path = %lib.root_path, error = %err, "failed to watch library");
        }
    }

    let handle = Arc::new(Mutex::new(watcher));
    let db_bg = db;
    tokio::spawn(async move {
        while let Some(library_id) = rx.recv().await {
            match db_bg.get_library(library_id).await {
                Ok(Some(lib)) => {
                    info!(library = %lib.name, "filesystem change detected, running incremental scan");
                    match scan_library(&db_bg, &lib).await {
                        Ok(report) => {
                            info!(
                                library = %lib.name,
                                added = report.added,
                                updated = report.updated,
                                removed = report.removed,
                                duration_ms = report.duration_ms,
                                "incremental scan complete"
                            );
                        }
                        Err(err) => {
                            error!(library = %lib.name, error = %err, "incremental scan failed");
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    error!(%library_id, error = %err, "failed to load library for watcher rescan");
                }
            }
        }
    });

    Ok(handle)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            error!(error = %err, "failed to install Ctrl+C handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(err) => {
                error!(error = %err, "failed to install SIGTERM handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
