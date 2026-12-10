//! Jellyfin auto-discovery: answer « who is JellyfinServer? » on UDP 7359 (CAR-223).
//!
//! Jellyfin apps (Swiftfin, Findroid, Jellyfin for Android TV, Streamyfin…) broadcast that
//! question on the local network and list every server that answers, so the user picks
//! Caramel instead of typing its address. The answer is the same JSON as Jellyfin's
//! `AutoDiscoveryHost` / `ServerDiscoveryInfo`: `{"Address","Id","Name","EndpointAddress"}`.
//!
//! Only devices on the local network get an answer: the reply is bigger than the question,
//! and a port forwarded to the Internet must not turn Caramel into a UDP amplifier.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket as StdUdpSocket};

use serde_json::json;
use tokio::net::UdpSocket;
use tracing::{debug, info, warn};

/// Port Jellyfin clients broadcast to.
pub const DISCOVERY_PORT: u16 = 7359;

/// The question, matched anywhere in the packet and ignoring case, like Jellyfin.
const QUESTION: &[u8] = b"who is jellyfinserver?";

/// Biggest question read; the real one is 22 bytes.
const MAX_QUESTION: usize = 512;

/// What a discovery answer says about this server.
#[derive(Debug, Clone)]
pub struct DiscoveryInfo {
    /// Address the HTTP server listens on (its port goes in the answer).
    pub listen_addr: SocketAddr,
    /// Same id as `/System/Info/Public`, so apps know it is the server they already saw.
    pub server_id: String,
    /// Same name as `/System/Info/Public`.
    pub server_name: String,
}

/// Starts answering on UDP 7359 in the background. Never fails the server: when the port is
/// taken (a Jellyfin on the same machine) or discovery is off, Caramel just stays silent.
pub fn spawn(info: DiscoveryInfo) {
    if std::env::var("CARAMEL_DISABLE_DISCOVERY").ok().as_deref() == Some("1") {
        info!("network discovery disabled (CARAMEL_DISABLE_DISCOVERY=1)");
        return;
    }
    // A server only reachable from this machine has nothing to announce.
    if info.listen_addr.ip().is_loopback() {
        return;
    }
    tokio::spawn(async move {
        let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), DISCOVERY_PORT);
        match UdpSocket::bind(bind).await {
            Ok(socket) => {
                info!(
                    port = DISCOVERY_PORT,
                    "answering Jellyfin network discovery"
                );
                serve(socket, info).await;
            }
            Err(err) => warn!(
                error = %err,
                port = DISCOVERY_PORT,
                "network discovery off: UDP port unavailable (another Jellyfin server?)"
            ),
        }
    });
}

/// Answers every discovery question received on `socket`, forever.
pub async fn serve(socket: UdpSocket, info: DiscoveryInfo) {
    let mut buf = [0u8; MAX_QUESTION];
    loop {
        let (len, peer) = match socket.recv_from(&mut buf).await {
            Ok(received) => received,
            Err(err) => {
                // Windows reports an ICMP « port unreachable » from an earlier send here.
                debug!(error = %err, "discovery receive failed");
                // Never spin on an error that repeats.
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        let Some(question) = buf.get(..len) else {
            continue;
        };
        if !is_question(question) || !is_local_peer(peer.ip()) {
            continue;
        }
        let Some(address) = answer_address(info.listen_addr, peer) else {
            continue;
        };
        let reply = answer(&address, &info.server_id, &info.server_name);
        match socket.send_to(&reply, peer).await {
            Ok(_) => debug!(%peer, %address, "answered network discovery"),
            Err(err) => debug!(error = %err, %peer, "discovery answer failed"),
        }
    }
}

/// True when the packet asks for Jellyfin servers.
#[must_use]
pub fn is_question(packet: &[u8]) -> bool {
    packet
        .windows(QUESTION.len())
        .any(|w| w.eq_ignore_ascii_case(QUESTION))
}

/// Home and office networks only: private IPv4, link-local, this machine. Anything else
/// (an Internet address reaching a forwarded port, Tailscale's 100.64/10) gets no answer.
#[must_use]
pub fn is_local_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .is_some_and(|v4| is_local_peer(IpAddr::V4(v4))),
    }
}

/// `http://<ip>:<port>` the app can reach: the bound IP when Caramel listens on one, else the
/// address of the network card the OS uses to reach the app (asked by connecting a UDP
/// socket, which sends nothing). So a NAS with Tailscale still answers with its home address.
#[must_use]
pub fn answer_address(listen_addr: SocketAddr, peer: SocketAddr) -> Option<String> {
    let ip = if listen_addr.ip().is_unspecified() {
        route_to(peer)?
    } else {
        listen_addr.ip()
    };
    Some(match ip {
        IpAddr::V4(v4) => format!("http://{v4}:{}", listen_addr.port()),
        IpAddr::V6(v6) => format!("http://[{v6}]:{}", listen_addr.port()),
    })
}

fn route_to(peer: SocketAddr) -> Option<IpAddr> {
    let socket = StdUdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(peer).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// The JSON Jellyfin sends back (`ServerDiscoveryInfo`).
#[must_use]
pub fn answer(address: &str, server_id: &str, server_name: &str) -> Vec<u8> {
    json!({
        "Address": address,
        "Id": server_id,
        "Name": server_name,
        "EndpointAddress": null,
    })
    .to_string()
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::net::Ipv6Addr;
    use std::time::Duration;

    #[test]
    fn recognises_the_jellyfin_question() {
        assert!(is_question(b"who is JellyfinServer?"));
        assert!(is_question(b"Who is JellyfinServer?\0"));
        assert!(is_question(b"xx WHO IS JELLYFINSERVER? yy"));
        assert!(!is_question(b"who is EmbyServer?"));
        assert!(!is_question(b"who is"));
        assert!(!is_question(b""));
    }

    #[test]
    fn answers_only_the_local_network() {
        for ip in [
            "192.168.31.20",
            "10.0.0.5",
            "172.20.1.1",
            "169.254.3.4",
            "127.0.0.1",
        ] {
            assert!(is_local_peer(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "100.101.102.103", "172.32.0.1"] {
            assert!(!is_local_peer(ip.parse().unwrap()), "{ip}");
        }
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 168, 1, 2).to_ipv6_mapped());
        assert!(is_local_peer(mapped));
        assert!(!is_local_peer(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    }

    #[test]
    fn answer_has_the_jellyfin_shape() {
        let raw = answer("http://192.168.31.70:8098", "abc", "Caramel");
        let v: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(v["Address"], "http://192.168.31.70:8098");
        assert_eq!(v["Id"], "abc");
        assert_eq!(v["Name"], "Caramel");
        assert!(v["EndpointAddress"].is_null());
        assert_eq!(v.as_object().unwrap().len(), 4);
    }

    #[test]
    fn bound_ip_wins_over_the_route() {
        let listen: SocketAddr = "192.168.1.9:8098".parse().unwrap();
        let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        assert_eq!(
            answer_address(listen, peer).as_deref(),
            Some("http://192.168.1.9:8098")
        );
        let any: SocketAddr = "0.0.0.0:8096".parse().unwrap();
        assert_eq!(
            answer_address(any, peer).as_deref(),
            Some("http://127.0.0.1:8096")
        );
    }

    #[tokio::test]
    async fn answers_a_client_over_udp() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server.local_addr().unwrap();
        tokio::spawn(serve(
            server,
            DiscoveryInfo {
                listen_addr: "0.0.0.0:8096".parse().unwrap(),
                server_id: "f00d".into(),
                server_name: "Caramel".into(),
            },
        ));

        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        // Ignored: not the question.
        client.send_to(b"hello", server_addr).await.unwrap();
        client
            .send_to(b"who is JellyfinServer?", server_addr)
            .await
            .unwrap();
        let mut buf = [0u8; 1024];
        let (len, from) = tokio::time::timeout(Duration::from_secs(5), client.recv_from(&mut buf))
            .await
            .expect("an answer")
            .unwrap();
        assert_eq!(from, server_addr);
        let v: Value = serde_json::from_slice(&buf[..len]).unwrap();
        assert_eq!(v["Address"], "http://127.0.0.1:8096");
        assert_eq!(v["Id"], "f00d");
        assert_eq!(v["Name"], "Caramel");
    }
}
