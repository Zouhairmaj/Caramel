//! Caramel Media Server CLI & HTTP server entrypoint.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use caramel_core::CaramelConfig;
use caramel_db::Database;
use caramel_scanner::{DEFAULT_DEBOUNCE, LibraryWatcher, scan_library};
use caramel_server::cli::{CliArgs, USAGE, format_version};
use caramel_server::metadata::enrich_library_metadata;
use caramel_server::tray::{TrayRuntimeConfig, is_tray_supported, run_tray_loop};
use caramel_server::{AppState, auth::load_or_create_secret, build_router};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

fn main() {
    let cli = match CliArgs::parse_env() {
        Ok(args) => args,
        Err(err) => {
            eprintln!("caramel: {err}");
            std::process::exit(2);
        }
    };

    if cli.show_help {
        print!("{USAGE}");
        return;
    }

    if cli.show_version {
        println!("{}", format_version());
        return;
    }

    if cli.tray && !is_tray_supported() {
        eprintln!(
            "caramel: --tray mode is only available on macOS and Windows desktop builds compiled with the 'tray' feature."
        );
        std::process::exit(1);
    }

    if let Err(err) = run(cli) {
        eprintln!("caramel-server fatal error: {err}");
        std::process::exit(1);
    }
}

fn run(cli: CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let boot_start = Instant::now();
    let mut config = CaramelConfig::load(cli.config.as_deref())?;
    cli.apply_to_config(&mut config);

    init_tracing(&config.log_level);

    if cli.tray {
        run_with_tray(cli, config, boot_start)
    } else {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        rt.block_on(async move {
            let server = bootstrap_server(&config, boot_start).await?;
            serve_until_shutdown(server, None).await
        })
    }
}

struct BootstrappedServer {
    db: Database,
    listener: TcpListener,
    local_addr: SocketAddr,
    app: axum::Router,
    initial_media_count: i64,
}

async fn bootstrap_server(
    config: &CaramelConfig,
    boot_start: Instant,
) -> Result<BootstrappedServer, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&config.data_dir)?;
    let secret = load_or_create_secret(&config.data_dir)?;
    let db = Database::connect(&config.database_url).await?;

    let watcher_handle = if std::env::var("CARAMEL_DISABLE_WATCHER").ok().as_deref() == Some("1") {
        None
    } else {
        match start_library_watcher(db.clone(), config.data_dir.clone()).await {
            Ok(w) => Some(w),
            Err(err) => {
                warn!(error = %err, "continuing without filesystem library watcher");
                None
            }
        }
    };

    let initial_media_count = db.count_media_items().await.unwrap_or(0);
    let state = AppState::new(db.clone(), secret, config.data_dir.clone(), watcher_handle);
    let app = build_router(state);

    let listener = TcpListener::bind(config.listen_addr).await?;
    let local_addr = listener.local_addr()?;

    info!(
        version = env!("CARGO_PKG_VERSION"),
        addr = %local_addr,
        boot_ms = boot_start.elapsed().as_millis(),
        "Caramel Media Server ready (zero telemetry, Direct Play enabled)"
    );

    Ok(BootstrappedServer {
        db,
        listener,
        local_addr,
        app,
        initial_media_count,
    })
}

async fn serve_until_shutdown(
    server: BootstrappedServer,
    external_shutdown: Option<oneshot::Receiver<()>>,
) -> Result<(), Box<dyn std::error::Error>> {
    axum::serve(server.listener, server.app)
        .with_graceful_shutdown(shutdown_signal(external_shutdown))
        .await?;

    info!("Caramel Media Server shut down cleanly");
    Ok(())
}

fn run_with_tray(
    cli: CliArgs,
    config: CaramelConfig,
    boot_start: Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let rt_handle = rt.handle().clone();

    let server = rt.block_on(bootstrap_server(&config, boot_start))?;
    let db = server.db.clone();
    let local_addr = server.local_addr;
    let initial_media_count = server.initial_media_count;

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let (server_done_tx, server_done_rx) = oneshot::channel::<()>();

    let server_thread = std::thread::Builder::new()
        .name("caramel-http".to_owned())
        .spawn(move || {
            if let Err(err) = rt.block_on(serve_until_shutdown(server, Some(shutdown_rx))) {
                error!(error = %err, "HTTP server exited with error");
            }
            let _ = server_done_tx.send(());
        })?;

    let executable_path =
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("caramel"));

    let tray_config = TrayRuntimeConfig {
        listen_addr: local_addr,
        initial_media_count,
        config_path: cli.config,
        port_override: cli.port,
        executable_path,
    };

    run_tray_loop(
        tray_config,
        db,
        rt_handle,
        shutdown_tx,
        server_done_rx,
        server_thread,
    )?;

    Ok(())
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
    data_dir: PathBuf,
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
                            enrich_library_metadata(&db_bg, &lib, &data_dir).await;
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

async fn shutdown_signal(external: Option<oneshot::Receiver<()>>) {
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

    let external_fut = async {
        match external {
            Some(rx) => {
                let _ = rx.await;
            }
            None => std::future::pending::<()>().await,
        }
    };

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
        () = external_fut => {},
    }
}
