//! Port 80 as well as the main port (CAR-360), so `http://caramel.local` opens Caramel
//! without `:8096`.
//!
//! A browser that is given no port goes to port 80. Caramel keeps its main port (8096, the
//! one the Jellyfin apps and Infuse use) and also takes port 80 when nothing else holds it and
//! the system lets it: the Mac (any app may since macOS 10.14), Windows, and a Linux service
//! given `CAP_NET_BIND_SERVICE` (the systemd unit of `caramel.video/install`). Elsewhere
//! (Synology, where DSM serves port 80; a Linux user service; port 80 taken), the bind fails
//! and Caramel stays on its main port only, as before. Nothing here can fail the server.

use std::net::SocketAddr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::net::TcpListener;
use tracing::{debug, info};

/// Environment variable that keeps Caramel off port 80 (`1`).
pub const DISABLE_ENV: &str = "CARAMEL_DISABLE_PORT_80";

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
/// or returns `None` (port taken, not allowed, or turned off with [`DISABLE_ENV`]).
pub async fn bind(listen_addr: SocketAddr) -> Option<TcpListener> {
    let _ = MAIN_ADDR.set(listen_addr);
    if std::env::var(DISABLE_ENV).ok().as_deref() == Some("1") {
        info!("port 80 left alone ({DISABLE_ENV}=1)");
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
            debug!(%addr, error = %err, "port 80 not available, staying on the main port only");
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
