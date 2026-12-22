//! Caramel Media Server CLI & HTTP server entrypoint.

// The installed Windows app (CARAMEL_WINDOWS_APP=1, see windows_app.rs) opens no console
// window. Its output then goes nowhere: it runs in the notification area and logs to a file.
#![cfg_attr(caramel_windows_app, windows_subsystem = "windows")]

// musl's allocator maps and unmaps each large buffer (HLS segments, read-ahead blocks) and
// serialises threads on one lock: jemalloc makes HLS segments 3x faster and direct play 1.7x
// on the static builds (CAR-342). On the Mac, macOS's allocator kept about 250 MB after 4 HLS
// players where jemalloc goes back to 40 MB (CAR-363). Windows and glibc Linux keep their
// system allocator.
#[cfg(any(target_env = "musl", target_os = "macos"))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use caramel_core::CaramelConfig;
use caramel_db::Database;
use caramel_scanner::{DEFAULT_DEBOUNCE, LibraryWatcher, scan_library};
use caramel_server::cli::{CliArgs, USAGE, format_version};
use caramel_server::logfile::{DEFAULT_KEEP, LogFileGuard, spawn_log_file};
use caramel_server::macos_app::{AppBundleDefaults, current_app_bundle_defaults};
use caramel_server::metadata::enrich_library_metadata;
use caramel_server::tray::{
    TrayRuntimeConfig, TrayServer, is_tray_supported, run_tray_loop, stopped_reason,
};
use caramel_server::windows_app::current_windows_app_defaults;
use caramel_server::{AppState, auth::load_or_create_secret, build_router};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

fn main() {
    let mut cli = match CliArgs::parse_env() {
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

    if cli.video_chip {
        let report = caramel_streamer::remux::video_transcode::video_chip_report();
        print!("{}", caramel_server::cli::format_video_chip(&report));
        // 0 when a chip was found, 3 when not: scripts can tell without reading the text.
        std::process::exit(if report.backend.is_some() { 0 } else { 3 });
    }

    // Opened as Caramel.app (Finder, login item) or as the installed Windows app (Start
    // menu, sign-in): menu bar / notification area mode, per-user folders.
    let app_bundle = current_app_bundle_defaults().or_else(current_windows_app_defaults);
    if app_bundle.is_some() && is_tray_supported() {
        cli.tray = true;
    }

    if cli.tray && !is_tray_supported() {
        eprintln!(
            "caramel: --tray mode is only available on macOS and Windows desktop builds compiled with the 'tray' feature."
        );
        std::process::exit(1);
    }

    // The app (Finder, Start menu, sign-in) has no console to show a fatal error in.
    let fatal_log = app_bundle.as_ref().map(|d| d.log_file.clone());
    if let Err(err) = run(cli, app_bundle) {
        eprintln!("caramel-server fatal error: {err}");
        if let Some(path) = fatal_log {
            append_fatal_error(&path, &err.to_string());
        }
        std::process::exit(1);
    }
}

/// Add a fatal error to the app's log file, also when it happened before logging started
/// (a missing or broken config file): the only place the app's errors can be read.
fn append_fatal_error(path: &Path, error: &str) {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "caramel-server fatal error: {error}");
    }
}

fn run(
    cli: CliArgs,
    app_bundle: Option<AppBundleDefaults>,
) -> Result<(), Box<dyn std::error::Error>> {
    let boot_start = Instant::now();
    // Finder starts apps in `/`: Caramel.app keeps data and logs in the user's Library
    // (the Windows app in %LOCALAPPDATA%\Caramel).
    let mut config = match &app_bundle {
        Some(defaults) => CaramelConfig::load_with_default_data_dir(
            cli.config.as_deref(),
            defaults.data_dir.clone(),
        )?,
        None => CaramelConfig::load(cli.config.as_deref())?,
    };
    cli.apply_to_config(&mut config);
    if let Some(defaults) = app_bundle
        && config.log_file.is_none()
    {
        config.log_file = Some(defaults.log_file);
    }

    // Dropped when `run` returns: every queued log line is written before exit.
    let _log_guard = init_tracing(&config);
    if _log_guard.is_none() {
        // No file is being written (none asked for, or it could not be opened):
        // `/api/v1/system/logs` must not serve a stale file from an earlier run.
        config.log_file = None;
    }

    // Before the runtime starts its threads, so every arena gets the same setting.
    match caramel_server::allocator::tune() {
        Ok(Some(tuning)) => info!(
            ?tuning,
            "memory allocator: freed memory goes back to the system"
        ),
        Ok(None) => {}
        Err(err) => {
            warn!(error = %err, "memory allocator: tuning failed, settings may be partly applied")
        }
    }

    let result = run_server(cli, config, boot_start);
    if let Err(err) = &result {
        error!(error = %err, "fatal error, Caramel is stopping");
    }
    result
}

fn run_server(
    cli: CliArgs,
    config: CaramelConfig,
    boot_start: Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    if cli.tray {
        run_with_tray(cli, config, boot_start)
    } else {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let served = rt.block_on(async move {
            let server = bootstrap_server(&config, boot_start).await?;
            serve_until_shutdown(server, None).await
        });
        // Dropping the runtime waits for every blocking task (a subtitle extraction stuck on
        // a sleeping disk…): bound that too, or `systemctl stop` hangs past the grace.
        rt.shutdown_timeout(SHUTDOWN_GRACE);
        served
    }
}

struct BootstrappedServer {
    db: Database,
    listener: TcpListener,
    /// Port 80 as well, when free and allowed: `http://caramel.local` without the port.
    port80: Option<TcpListener>,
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
    caramel_server::hardware::load_video_chip_preference(&config.data_dir);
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

    // Thumbnails of files removed while the server was off (CAR-97).
    {
        let db = db.clone();
        let data_dir = config.data_dir.clone();
        tokio::spawn(async move {
            caramel_server::routes::trickplay::forget_removed_files(&db, &data_dir).await;
        });
    }

    // Libraries enriched before genres and vote counts were stored get them now, in the background.
    {
        let db = db.clone();
        let data_dir = config.data_dir.clone();
        tokio::spawn(async move {
            caramel_server::metadata::backfill_genres_for_all_libraries(&db, &data_dir).await;
            // Then the TMDB vote counts behind « 8.2 on TMDB · 29.7K votes » (CAR-195).
            caramel_server::metadata::backfill_rating_votes_for_all_libraries(&db, &data_dir).await;
            // Then the other titles of each film and series, for search (CAR-349).
            caramel_server::metadata::backfill_alt_titles_for_all_libraries(&db, &data_dir).await;
        });
    }

    let initial_media_count = db.count_media_items().await.unwrap_or(0);
    let state = AppState::new(db.clone(), secret, config.data_dir.clone(), watcher_handle)
        .with_log_file(config.log_file.clone());
    // Catalog answers nobody asked for in a while give their memory back.
    {
        let cache = Arc::clone(&state.catalog_cache);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tick.tick().await;
                cache.purge_idle(caramel_server::catalog_cache::IDLE_TTL);
            }
        });
    }
    // Blurred previews of the posters for the Jellyfin apps (CAR-343).
    caramel_server::blurhash::spawn(
        Arc::clone(&state.blur_hashes),
        db.clone(),
        state.artwork_dir(),
    );
    // Subtitles found online for new files, when the owner turned that on (CAR-169).
    caramel_server::auto_subtitles::spawn(state.clone());
    let server_id = caramel_server::jellyfin::server_id(&state);
    let app = build_router(state);

    let listener = TcpListener::bind(config.listen_addr).await?;
    let local_addr = listener.local_addr()?;
    // Port 80 too when nothing else holds it (CAR-360); the main port stays for the apps.
    let port80 = caramel_server::port80::bind(local_addr).await;

    // Jellyfin apps find Caramel on the local network by themselves (CAR-223).
    caramel_server::discovery::spawn(caramel_server::discovery::DiscoveryInfo {
        listen_addr: local_addr,
        server_id,
        server_name: caramel_server::jellyfin::SERVER_NAME.to_owned(),
    });
    // Browsers on the home network open http://caramel.local:<port> (CAR-110).
    caramel_server::mdns::spawn(local_addr);

    info!(
        version = env!("CARGO_PKG_VERSION"),
        addr = %local_addr,
        boot_ms = boot_start.elapsed().as_millis(),
        "Caramel Media Server ready (zero telemetry, Direct Play enabled)"
    );

    Ok(BootstrappedServer {
        db,
        listener,
        port80,
        local_addr,
        app,
        initial_media_count,
    })
}

/// How long open connections get to finish once the server is asked to stop.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

async fn serve_until_shutdown(
    server: BootstrappedServer,
    external_shutdown: Option<oneshot::Receiver<()>>,
) -> Result<(), Box<dyn std::error::Error>> {
    // Connect info gives the request log the client's IP address.
    let (asked_tx, asked_rx) = oneshot::channel::<()>();
    let stopping = tokio_util::sync::CancellationToken::new();
    // Port 80 serves the same app and stops with the main port (CAR-360).
    let port80_task = server.port80.map(|port80| {
        let app = server
            .app
            .clone()
            .into_make_service_with_connect_info::<SocketAddr>();
        let stopping = stopping.clone();
        tokio::spawn(async move {
            let served = axum::serve(port80, app)
                .with_graceful_shutdown(stopping.cancelled_owned())
                .await;
            caramel_server::port80::stopped();
            if let Err(err) = served {
                warn!(error = %err, "port 80 stopped answering");
            }
        })
    });
    let serve = axum::serve(
        server.listener,
        server
            .app
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal(external_shutdown).await;
        // Other devices forget caramel.local now, not when their cache runs out.
        caramel_server::mdns::stop();
        stopping.cancel();
        let _ = asked_tx.send(());
    });
    // A graceful shutdown waits for every open connection, and a film being streamed (or an
    // idle keep-alive) can hold one for hours: Quit, Restart and `systemctl stop` must not.
    let grace = async {
        if asked_rx.await.is_ok() {
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    // Both ports finish their open requests within the same grace period: the runtime is
    // dropped right after this returns, which would cut a port 80 answer short.
    let both = async {
        let result = std::future::IntoFuture::into_future(serve).await;
        if let Some(task) = port80_task {
            let _ = task.await;
        }
        result
    };

    tokio::select! {
        result = both => {
            result?;
            info!("Caramel Media Server shut down cleanly");
        }
        () = grace => {
            warn!(
                grace_secs = SHUTDOWN_GRACE.as_secs(),
                "connections still open after the shutdown grace period, stopping anyway"
            );
        }
    }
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

    let executable_path =
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("caramel"));
    let mut tray_config = TrayRuntimeConfig {
        listen_addr: config.listen_addr,
        initial_media_count: 0,
        config_path: cli.config,
        port_override: cli.port,
        executable_path,
        log_file: config.log_file.clone(),
        data_dir: config.data_dir.clone(),
    };

    // A server that cannot start (port already used…) still gets its menu bar icon,
    // showing why and offering to start again, instead of silently exiting.
    let server = match rt.block_on(bootstrap_server(&config, boot_start)) {
        Ok(server) => server,
        Err(err) => {
            let reason = stopped_reason(&err.to_string(), config.listen_addr.port());
            error!(error = %err, %reason, "server could not start, menu bar app shows it as stopped");
            let _keep_runtime_alive = rt;
            run_tray_loop(tray_config, None, Some(reason), rt_handle)?;
            return Ok(());
        }
    };
    let db = server.db.clone();
    tray_config.listen_addr = server.local_addr;
    tray_config.initial_media_count = server.initial_media_count;

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let (server_done_tx, server_done_rx) = oneshot::channel::<()>();

    let server_thread = std::thread::Builder::new()
        .name("caramel-http".to_owned())
        .spawn(move || {
            if let Err(err) = rt.block_on(serve_until_shutdown(server, Some(shutdown_rx))) {
                error!(error = %err, "HTTP server exited with error");
            }
            let _ = server_done_tx.send(());
            // Same bound as without the tray: never wait for a stuck blocking task.
            rt.shutdown_timeout(SHUTDOWN_GRACE);
        })?;

    run_tray_loop(
        tray_config,
        Some(TrayServer {
            db,
            shutdown_tx,
            server_done_rx,
            server_thread,
        }),
        None,
        rt_handle,
    )?;

    Ok(())
}

fn init_tracing(config: &CaramelConfig) -> Option<LogFileGuard> {
    let default_level = &config.log_level;
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("caramel={default_level},tower_http=info")));

    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact();

    let mut file_error = None;
    if let Some(path) = &config.log_file {
        let max_bytes = config.log_max_size_mb.max(1).saturating_mul(1024 * 1024);
        match spawn_log_file(path, max_bytes, DEFAULT_KEEP) {
            Ok((writer, guard)) => {
                builder.with_ansi(false).with_writer(writer).init();
                install_panic_logger();
                info!(
                    path = %path.display(),
                    max_size_mb = config.log_max_size_mb,
                    kept_copies = DEFAULT_KEEP,
                    level = %default_level,
                    "writing logs to file"
                );
                return Some(guard);
            }
            Err(err) => file_error = Some((path.clone(), err)),
        }
    }

    builder.init();
    install_panic_logger();
    if let Some((path, err)) = file_error {
        warn!(path = %path.display(), error = %err, "cannot open log file, logging to the console instead");
    }
    None
}

/// Send panics to the log (file included) as well as to stderr.
fn install_panic_logger() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let location = panic
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = panic
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        error!(%location, %message, "panic");
        default_hook(panic);
    }));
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
        // A migration that teaches the probe something new (Dolby Atmos, HDR10+) resets the
        // stored modification time of every file: read those files again once, right away,
        // so the catalog is up to date without anyone having to start a scan.
        for lib in &libraries {
            let needs_reprobe = match db_bg.list_library_files(lib.id).await {
                Ok(files) => files.iter().any(|f| f.modified_at.timestamp() == 0),
                Err(err) => {
                    warn!(library = %lib.name, error = %err, "failed to list library files");
                    false
                }
            };
            if !needs_reprobe || !Path::new(&lib.root_path).exists() {
                continue;
            }
            info!(library = %lib.name, "re-reading media files after an upgrade");
            match scan_library(&db_bg, lib).await {
                Ok(report) => info!(
                    library = %lib.name,
                    updated = report.updated,
                    errors = report.errors.len(),
                    duration_ms = report.duration_ms,
                    "upgrade scan complete"
                ),
                Err(err) => error!(library = %lib.name, error = %err, "upgrade scan failed"),
            }
        }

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
                                errors = report.errors.len(),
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
