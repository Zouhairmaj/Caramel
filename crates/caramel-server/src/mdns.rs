//! `caramel.local` on the home network (mDNS, CAR-110).
//!
//! Caramel answers multicast DNS for the name `caramel.local` and announces itself as an
//! `_http._tcp` service, so a browser on the same network opens `http://caramel.local:<port>`
//! instead of the server's IP address. When another device already uses `caramel.local`
//! (a second Caramel on the network), the mDNS probe picks `caramel-2.local` on its own and
//! the new name is logged. Two Caramel servers on the same machine share `caramel.local`
//! (same address) and differ only by their service name, `Caramel (2)`.
//!
//! `.local` names only work on the local network: not through Tailscale, and not from a Docker
//! container on the default bridge network (multicast does not cross it). Nothing here can
//! fail the server: without a usable network interface, Caramel just stays silent.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Mutex, PoisonError};

use mdns_sd::{DaemonEvent, RRType, ServiceDaemon, ServiceInfo};
use tracing::{debug, info, warn};

/// Host name announced on the local network.
pub const HOST_NAME: &str = "caramel.local.";

/// Service type announced, so service browsers (Bonjour, Avahi) list Caramel as a web server.
pub const SERVICE_TYPE: &str = "_http._tcp.local.";

/// Name of the service instance, as service browsers show it.
pub const INSTANCE_NAME: &str = "Caramel";

/// Environment variable that turns the announcement off (`1`).
pub const DISABLE_ENV: &str = "CARAMEL_DISABLE_MDNS";

/// The running responder, kept so [`stop`] can say goodbye on shutdown.
static DAEMON: Mutex<Option<ServiceDaemon>> = Mutex::new(None);

/// The names Caramel answers for (CAR-360), shown in the menu and the web app.
///
/// `caramel.local` while the responder runs, except on the interfaces where a conflict made
/// it pick another name (`caramel-2.local`): `mdns-sd` renames per interface.
struct Names {
    /// The responder is running. Set before it can report a rename, cleared by [`stop`]
    /// under the same lock as the renames, so a late report cannot bring a name back.
    active: bool,
    /// Interface name → the host name taken on it after a conflict.
    renamed: BTreeMap<String, String>,
}

static NAMES: Mutex<Names> = Mutex::new(Names {
    active: false,
    renamed: BTreeMap::new(),
});

fn names() -> std::sync::MutexGuard<'static, Names> {
    NAMES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The name this server answers for on the home network reached through `home_ip`
/// (`caramel.local`, or `caramel-2.local` after a conflict there), or `None` while it
/// announces nothing, or when a rename happened and the interface of `home_ip` is unknown.
#[must_use]
pub fn local_name_for(home_ip: Option<IpAddr>) -> Option<String> {
    let names = names();
    if !names.active {
        return None;
    }
    if names.renamed.is_empty() {
        return Some(default_name().to_owned());
    }
    let renamed = names.renamed.clone();
    drop(names);
    let interface = home_ip.and_then(interface_of);
    pick_name(&renamed, interface.as_deref())
}

/// `caramel.local`, without the trailing dot.
fn default_name() -> &'static str {
    HOST_NAME.trim_end_matches('.')
}

/// The name answered on `interface` once some interfaces were renamed: the rename there,
/// else `caramel.local`. `None` when the interface is unknown: the IP address is shown
/// rather than a name that may not answer on the home network.
#[must_use]
pub fn pick_name(renamed: &BTreeMap<String, String>, interface: Option<&str>) -> Option<String> {
    let interface = interface?;
    Some(
        renamed
            .get(interface)
            .cloned()
            .unwrap_or_else(|| default_name().to_owned()),
    )
}

/// The name of the network interface that holds `ip`.
fn interface_of(ip: IpAddr) -> Option<String> {
    if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .find(|interface| interface.ip() == ip)
        .map(|interface| interface.name)
}

/// `http://<name>` when Caramel also answers on port 80, else `http://<name>:<port>`.
#[must_use]
pub fn name_url(name: &str, port: u16, on_port_80: bool) -> String {
    if on_port_80 || port == 80 {
        format!("http://{name}")
    } else {
        format!("http://{name}:{port}")
    }
}

/// What gets announced for a server listening on `listen_addr`, or `None` when nothing
/// should be: a server only reachable from this machine has nothing to announce.
pub fn service_info(listen_addr: SocketAddr) -> Option<ServiceInfo> {
    let ip = listen_addr.ip();
    if ip.is_loopback() {
        return None;
    }
    // Listening on every address: announce the addresses of each interface as they come and
    // go. Listening on one address: announce only that one.
    let addrs = if ip.is_unspecified() {
        String::new()
    } else {
        ip.to_string()
    };
    let properties: [(&str, &str); 1] = [("path", "/")];
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        INSTANCE_NAME,
        HOST_NAME,
        addrs.as_str(),
        listen_addr.port(),
        &properties[..],
    )
    .ok()?;
    Some(if ip.is_unspecified() {
        info.enable_addr_auto()
    } else {
        info
    })
}

/// Starts answering for `caramel.local` in the background (one thread, owned by `mdns-sd`).
pub fn spawn(listen_addr: SocketAddr) {
    if std::env::var(DISABLE_ENV).ok().as_deref() == Some("1") {
        info!("caramel.local disabled ({DISABLE_ENV}=1)");
        return;
    }
    let Some(info) = service_info(listen_addr) else {
        return;
    };
    let daemon = match ServiceDaemon::new() {
        Ok(daemon) => daemon,
        Err(err) => {
            warn!(error = %err, "caramel.local off: mDNS could not start");
            return;
        }
    };
    // Before `register`: a rename reported right after it must not be overwritten.
    {
        let mut names = names();
        names.active = true;
        names.renamed.clear();
    }
    log_name_changes(&daemon);
    if let Err(err) = daemon.register(info) {
        warn!(error = %err, "caramel.local off: mDNS announcement failed");
        names().active = false;
        let _ = daemon.shutdown();
        return;
    }
    info!(
        url = %name_url(
            default_name(),
            listen_addr.port(),
            crate::port80::is_listening()
        ),
        "announcing caramel.local on the local network"
    );
    *DAEMON.lock().unwrap_or_else(PoisonError::into_inner) = Some(daemon);
}

/// Stops answering and tells the network the name is gone, so other devices forget it now
/// rather than after their cache expires. Does nothing when [`spawn`] did not start.
pub fn stop() {
    let daemon = DAEMON.lock().unwrap_or_else(PoisonError::into_inner).take();
    {
        let mut names = names();
        names.active = false;
        names.renamed.clear();
    }
    if let Some(daemon) = daemon {
        // `shutdown` unregisters every service first, which sends the goodbye packets.
        if let Err(err) = daemon.shutdown() {
            debug!(error = %err, "mDNS shutdown failed");
        }
    }
}

/// Logs once when a name conflict made the responder pick another host name
/// (`caramel-2.local`). Two Caramel servers on the same machine answer with the same
/// address, which mDNS does not count as a conflict: only their service names differ.
fn log_name_changes(daemon: &ServiceDaemon) {
    let Ok(events) = daemon.monitor() else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("caramel-mdns-events".to_owned())
        .spawn(move || {
            let mut logged = std::collections::HashSet::new();
            // Ends when the daemon shuts down and drops its side of the channel.
            while let Ok(event) = events.recv() {
                let DaemonEvent::NameChange(change) = event else {
                    continue;
                };
                if matches!(change.rr_type, RRType::A | RRType::AAAA) {
                    let url = change.new_name.trim_end_matches('.');
                    {
                        let mut names = names();
                        if !names.active {
                            continue;
                        }
                        names
                            .renamed
                            .insert(change.intf_name.clone(), url.to_owned());
                    }
                    // The same change is reported per record and per interface.
                    if !logged.insert(change.new_name.clone()) {
                        continue;
                    }
                    warn!(
                        interface = %change.intf_name,
                        new_name = %url,
                        "caramel.local is already used by another device on this network, \
                         Caramel answers on this name instead"
                    );
                } else if logged.insert(change.new_name.clone()) {
                    debug!(new_name = %change.new_name, "mDNS service name changed");
                }
            }
        });
    if let Err(err) = spawned {
        debug!(error = %err, "mDNS event thread not started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn a_rename_on_one_interface_only_changes_the_name_shown_for_that_interface() {
        let renamed = BTreeMap::from([("eth1".to_owned(), "caramel-2.local".to_owned())]);
        assert_eq!(
            pick_name(&renamed, Some("eth1")).as_deref(),
            Some("caramel-2.local")
        );
        assert_eq!(
            pick_name(&renamed, Some("eth0")).as_deref(),
            Some("caramel.local")
        );
        assert_eq!(
            pick_name(&renamed, None),
            None,
            "unknown interface: show the IP"
        );
    }

    #[test]
    fn a_server_listening_everywhere_announces_caramel_local_on_its_port() {
        let info = service_info(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8098))
            .expect("announced");
        assert_eq!(info.get_hostname(), "caramel.local.");
        assert_eq!(info.get_port(), 8098);
        assert_eq!(info.get_fullname(), "Caramel._http._tcp.local.");
        assert!(
            info.is_addr_auto(),
            "every interface's addresses are announced"
        );
    }

    #[test]
    fn a_server_bound_to_one_address_announces_only_that_address() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 31, 70));
        let info = service_info(SocketAddr::new(ip, 8096)).expect("announced");
        assert!(!info.is_addr_auto());
        let addrs: Vec<IpAddr> = info.get_addresses().iter().copied().collect();
        assert_eq!(addrs, vec![ip]);
    }

    #[test]
    fn a_server_only_reachable_from_this_machine_announces_nothing() {
        assert!(service_info(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8096)).is_none());
        assert!(service_info(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 8096)).is_none());
    }

    #[test]
    fn stop_without_start_does_nothing() {
        stop();
        assert_eq!(local_name_for(None), None);
    }

    #[test]
    fn the_name_address_leaves_the_port_out_only_on_port_80() {
        assert_eq!(
            name_url("caramel.local", 8096, false),
            "http://caramel.local:8096"
        );
        assert_eq!(
            name_url("caramel.local", 8096, true),
            "http://caramel.local"
        );
        assert_eq!(
            name_url("caramel-2.local", 80, false),
            "http://caramel-2.local"
        );
    }
}
