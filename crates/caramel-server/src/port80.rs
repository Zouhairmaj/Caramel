//! Port 80 as well as the main port (CAR-360), so `http://caramel.local` opens Caramel
//! without `:8096`.
//!
//! A browser that is given no port goes to port 80. Caramel keeps its main port (8096, the
//! one the Jellyfin apps and Infuse use) and also takes port 80 when nothing else holds it and
//! the system lets it.
//!
//! - Mac and Windows apps: on by default (any app may bind it since macOS 10.14), off with
//!   [`DISABLE_ENV`]. Their firewall allows the app, so port 80 is reachable exactly where the
//!   main port already is.
//! - Linux and Docker: off unless [`ENABLE_ENV`] is set. On a server or VPS, port 80 is the
//!   port firewalls most often leave open to the Internet, while 8096 is usually closed, so
//!   taking it by default would show the sign-in page to the Internet.
//!
//! When the bind fails (port taken, DSM on Synology, no `CAP_NET_BIND_SERVICE`), Caramel stays
//! on its main port only, as before. Nothing here can fail the server.

use std::net::SocketAddr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::net::TcpListener;
use tracing::{debug, info};

/// Environment variable that keeps the Mac and Windows apps off port 80 (`1`).
pub const DISABLE_ENV: &str = "CARAMEL_DISABLE_PORT_80";

/// Environment variable that lets Caramel take port 80 on Linux and in Docker (`1`).
pub const ENABLE_ENV: &str = "CARAMEL_PORT_80";

/// Whether this build takes port 80 without being asked: the Mac and Windows apps only.
const ON_BY_DEFAULT: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Whether to try port 80, from the build's default and the two variables (`1` each).
/// Turning it off wins over turning it on.
#[must_use]
pub const fn wanted(on_by_default: bool, enabled: bool, disabled: bool) -> bool {
    !disabled && (on_by_default || enabled)
}

/// Whether Caramel answers on port 80 right now.
static LISTENING: AtomicBool = AtomicBool::new(false);

/// The main address the server listens on, for the addresses Settings shows.
static MAIN_ADDR: OnceLock<SocketAddr> = OnceLock::new();

/// The main address the server listens on (its port is the one the apps use), once known.
#[must_use]
pub fn main_addr() -> Option<SocketAddr> {
    MAIN_ADDR.get().copied()
}

/// Whether Caramel answers on port 80 right now, besides its main port.
#[must_use]
pub fn is_listening() -> bool {
    LISTENING.load(Ordering::Relaxed)
}

/// The port 80 address to take next to `listen_addr`, or `None` when there is none to take:
/// the main port is already 80, or the server is only reachable from this machine.
#[must_use]
pub fn second_addr(listen_addr: SocketAddr) -> Option<SocketAddr> {
    if listen_addr.port() == 80 || listen_addr.ip().is_loopback() {
        return None;
    }
    Some(SocketAddr::new(listen_addr.ip(), 80))
}

/// Records `listen_addr` as the main address, then takes port 80 next to it when it can,
/// or returns `None` (not wanted, port taken or not allowed).
pub async fn bind(listen_addr: SocketAddr) -> Option<TcpListener> {
    let _ = MAIN_ADDR.set(listen_addr);
    let set = |name: &str| std::env::var(name).ok().as_deref() == Some("1");
    if !wanted(ON_BY_DEFAULT, set(ENABLE_ENV), set(DISABLE_ENV)) {
        debug!("port 80 left alone (on Linux and Docker, {ENABLE_ENV}=1 turns it on)");
        return None;
    }
    let addr = second_addr(listen_addr)?;
    match TcpListener::bind(addr).await {
        Ok(listener) => {
            LISTENING.store(true, Ordering::Relaxed);
            info!(%addr, "also answering on port 80: http://caramel.local works without the port");
            Some(listener)
        }
        Err(err) => {
            info!(%addr, error = %err, "port 80 not available, staying on the main port only");
            None
        }
    }
}

/// Port 80 was let go (the server is stopping).
pub fn stopped() {
    LISTENING.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn port_80_is_taken_next_to_the_main_address() {
        let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8096);
        assert_eq!(
            second_addr(any),
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 80))
        );
        let lan = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 31, 70)), 8098);
        assert_eq!(second_addr(lan).map(|a| a.ip()), Some(lan.ip()));
    }

    #[test]
    fn port_80_is_automatic_on_the_apps_and_asked_for_on_servers() {
        // Mac and Windows apps: on unless turned off.
        assert!(wanted(true, false, false));
        assert!(!wanted(true, false, true));
        // Linux and Docker: off unless asked for.
        assert!(!wanted(false, false, false));
        assert!(wanted(false, true, false));
        // Turning it off wins.
        assert!(!wanted(false, true, true));
    }

    #[test]
    fn nothing_more_to_take_on_port_80_or_for_this_machine_only() {
        assert_eq!(
            second_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 80)),
            None
        );
        assert_eq!(
            second_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8096)),
            None
        );
    }
}
