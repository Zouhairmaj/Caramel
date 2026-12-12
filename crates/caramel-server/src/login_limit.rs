//! Brute-force protection for password checks (web `/api/v1/auth/login`, Jellyfin
//! `/Users/AuthenticateByName`, and the current-password check of `/account/password`).
//!
//! Every attempt is counted *before* the password is checked, under one lock, so parallel
//! requests cannot all slip past the limit while Argon2 runs. A success gives the attempt
//! back. After [`MAX_FAILURES`] attempts inside [`WINDOW`], further attempts for that key are
//! refused until the window ends, without checking the password.
//!
//! Keys:
//! - **Client IP**, for every peer except loopback. Behind a local reverse proxy (Tailscale
//!   Funnel, Caddy…) every request comes from 127.0.0.1, and blocking that address would
//!   lock everyone out.
//! - **Username**, for attempts from loopback (so from the Internet through Funnel) or from
//!   public addresses. Attempts from the home network or the tailnet (private, CGNAT and
//!   link-local addresses) skip it: a stranger hammering `alex` through Funnel can block
//!   that name for strangers, but never for Alex at home. Those peers keep their own
//!   per-IP limit.
//!
//! The table is bounded (`MAX_TRACKED_KEYS`): when full, the entry with the fewest counted
//! attempts (the stalest among those) is evicted, and never a name or address that is
//! blocked right now: a flood of made-up usernames pushes its own entries out, not the
//! block on a real account. When every entry is a running block, new names and new
//! addresses are refused until one expires, home network included: getting there takes
//! five attempts on each of `MAX_TRACKED_KEYS` names, every 15 minutes. State lives in
//! memory only: a restart forgets it.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// Attempts allowed per key inside one [`WINDOW`].
pub const MAX_FAILURES: u32 = 5;
/// Length of the counting window, and of the block once [`MAX_FAILURES`] is reached.
pub const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Upper bound on tracked keys, so a flood of random usernames cannot grow memory.
const MAX_TRACKED_KEYS: usize = 4096;

#[derive(Debug, Clone, Copy)]
struct Attempts {
    failures: u32,
    window_start: Instant,
}

/// In-memory failed sign-in counter, shared through [`crate::AppState`].
#[derive(Debug, Default)]
pub struct LoginLimiter {
    entries: Mutex<HashMap<String, Attempts>>,
}

/// An attempt that was counted and may now check the password.
#[derive(Debug)]
#[must_use = "report the outcome with LoginLimiter::succeeded or drop it on failure"]
pub struct Reservation {
    keys: Vec<String>,
}

/// Home network or tailnet: RFC 1918 / CGNAT (Tailscale 100.64/10) / link-local / IPv6 ULA.
fn is_private_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_link_local() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Usernames longer than this are keyed by a digest, so the table never holds big strings.
/// Accounts are created with at most 64 characters, so such names match no account anyway.
const MAX_KEYED_USERNAME_LEN: usize = 64;

fn username_key(username: &str) -> String {
    let name = username.trim().to_ascii_lowercase();
    if name.len() <= MAX_KEYED_USERNAME_LEN {
        return format!("u:{name}");
    }
    let digest = Sha256::digest(name.as_bytes());
    format!("u#{}", URL_SAFE_NO_PAD.encode(digest))
}

/// Keys for one attempt (see the module docs).
fn keys(username: &str, ip: Option<IpAddr>) -> Vec<String> {
    let mut out = Vec::with_capacity(2);
    // IPv4 clients of a `[::]` listener arrive as `::ffff:a.b.c.d`: classify the IPv4 address.
    let ip = ip.map(|ip| ip.to_canonical());
    if !ip.is_some_and(is_private_peer) {
        out.push(username_key(username));
    }
    if let Some(ip) = ip.filter(|ip| !ip.is_loopback()) {
        out.push(format!("ip:{ip}"));
    }
    out
}

impl LoginLimiter {
    /// Count an attempt before checking the password. `Err(wait)` when it must be refused,
    /// with the time left before retrying (nothing is counted then).
    pub fn reserve(&self, username: &str, ip: Option<IpAddr>) -> Result<Reservation, Duration> {
        self.reserve_at(username, ip, Instant::now())
    }

    /// The password was right: give the attempt back and clear the username's counter.
    pub fn succeeded(&self, reservation: Reservation) {
        let Ok(mut map) = self.entries.lock() else {
            return;
        };
        for key in reservation.keys {
            if key.starts_with("u:") {
                map.remove(&key);
            } else if let Some(entry) = map.get_mut(&key) {
                entry.failures = entry.failures.saturating_sub(1);
            }
        }
    }

    /// The password was never checked (server busy): give the attempt back on every key.
    pub fn cancel(&self, reservation: Reservation) {
        let Ok(mut map) = self.entries.lock() else {
            return;
        };
        for key in reservation.keys {
            if let Some(entry) = map.get_mut(&key) {
                entry.failures = entry.failures.saturating_sub(1);
                // Nothing left to remember: do not let unchecked attempts hold a slot.
                if entry.failures == 0 {
                    map.remove(&key);
                }
            }
        }
    }

    fn reserve_at(
        &self,
        username: &str,
        ip: Option<IpAddr>,
        now: Instant,
    ) -> Result<Reservation, Duration> {
        let keys = keys(username, ip);
        let Ok(mut map) = self.entries.lock() else {
            // A poisoned lock only follows a panic elsewhere: fail closed.
            return Err(WINDOW);
        };

        let wait = keys
            .iter()
            .filter_map(|key| map.get(key))
            .filter(|a| a.failures >= MAX_FAILURES)
            .filter_map(|a| (a.window_start + WINDOW).checked_duration_since(now))
            .filter(|wait| !wait.is_zero())
            .max();
        if let Some(wait) = wait {
            return Err(wait);
        }

        // Make room first, so that nothing is counted when the attempt has to be refused.
        let count_missing = |map: &HashMap<String, Attempts>| {
            keys.iter().filter(|key| !map.contains_key(*key)).count()
        };
        if map.len() + count_missing(&map) > MAX_TRACKED_KEYS {
            map.retain(|_, a| now.duration_since(a.window_start) < WINDOW);
        }
        // Clearing may have removed an expired key of this attempt: count again.
        let missing = count_missing(&map);
        while map.len() + missing > MAX_TRACKED_KEYS {
            // Never a running block (the table was just cleared of expired windows, so
            // `failures >= MAX_FAILURES` means blocked now), nor this attempt's own keys.
            let evictable = map
                .iter()
                .filter(|(k, a)| a.failures < MAX_FAILURES && !keys.contains(*k))
                .min_by_key(|(_, a)| (a.failures, a.window_start))
                .map(|(k, _)| k.clone());
            match evictable {
                Some(key) => {
                    map.remove(&key);
                }
                None => {
                    // Wait until enough blocks expire to make room for every missing key.
                    // This attempt's own entries do not count: once expired, they are
                    // missing again.
                    let needed = map.len() + missing - MAX_TRACKED_KEYS;
                    let mut expiries: Vec<Duration> = map
                        .iter()
                        .filter(|(k, _)| !keys.contains(*k))
                        .filter_map(|(_, a)| (a.window_start + WINDOW).checked_duration_since(now))
                        .collect();
                    let nth = needed.saturating_sub(1);
                    let wait = if nth < expiries.len() {
                        *expiries.select_nth_unstable(nth).1
                    } else {
                        WINDOW
                    };
                    return Err(wait);
                }
            }
        }

        for key in &keys {
            let entry = map.entry(key.clone()).or_insert(Attempts {
                failures: 0,
                window_start: now,
            });
            if now.duration_since(entry.window_start) >= WINDOW {
                *entry = Attempts {
                    failures: 0,
                    window_start: now,
                };
            }
            entry.failures = entry.failures.saturating_add(1);
        }
        Ok(Reservation { keys })
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.lock().map(|m| m.len()).unwrap_or_default()
    }
}

/// Message for a refused attempt, in whole minutes (at least 1).
#[must_use]
pub fn retry_message(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60).max(1);
    format!("too many failed sign-in attempts, try again in {minutes} min")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const REMOTE: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)));
    const LOCAL: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
    const LAN: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::new(192, 168, 31, 20)));
    const TAILNET: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::new(100, 101, 102, 103)));

    fn fail(limiter: &LoginLimiter, user: &str, ip: Option<IpAddr>, at: Instant) {
        drop(limiter.reserve_at(user, ip, at).expect("not blocked yet"));
    }

    #[test]
    fn blocks_a_username_after_max_failures_then_releases_it() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            fail(&limiter, "Alice", LOCAL, t0);
        }
        assert!(
            limiter.reserve_at("alice", LOCAL, t0).is_err(),
            "case-insensitive"
        );
        assert!(
            limiter.reserve_at("bob", LOCAL, t0).is_ok(),
            "loopback IP not blocked"
        );
        assert!(limiter.reserve_at("alice", LOCAL, t0 + WINDOW).is_ok());
    }

    #[test]
    fn parallel_attempts_are_counted_before_the_password_check() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        // Reservations still in flight (Argon2 running) already count.
        let in_flight: Vec<_> = (0..MAX_FAILURES)
            .map(|_| limiter.reserve_at("boss", LOCAL, t0).expect("within limit"))
            .collect();
        assert!(limiter.reserve_at("boss", LOCAL, t0).is_err());
        drop(in_flight);
    }

    #[test]
    fn home_network_and_tailnet_ignore_the_username_lock() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            fail(&limiter, "owner", LOCAL, t0);
        }
        assert!(limiter.reserve_at("owner", LOCAL, t0).is_err());
        assert!(limiter.reserve_at("owner", LAN, t0).is_ok());
        assert!(limiter.reserve_at("owner", TAILNET, t0).is_ok());
        let ula = Some(IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0, 0, 0, 0, 0, 1)));
        assert!(limiter.reserve_at("owner", ula, t0).is_ok());
        // …but a LAN device guessing still hits its own per-IP limit.
        for _ in 0..MAX_FAILURES - 1 {
            fail(&limiter, "x", LAN, t0);
        }
        assert!(limiter.reserve_at("y", LAN, t0).is_err());
    }

    #[test]
    fn blocks_a_remote_ip_across_usernames() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for i in 0..MAX_FAILURES {
            fail(&limiter, &format!("user{i}"), REMOTE, t0);
        }
        assert!(limiter.reserve_at("someone-else", REMOTE, t0).is_err());
        assert!(limiter.reserve_at("someone-else", None, t0).is_ok());
    }

    #[test]
    fn success_clears_the_username_counter() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES - 1 {
            fail(&limiter, "carol", LOCAL, t0);
        }
        let ok = limiter.reserve_at("carol", LOCAL, t0).expect("last try");
        limiter.succeeded(ok);
        fail(&limiter, "carol", LOCAL, t0);
        assert!(limiter.reserve_at("carol", LOCAL, t0).is_ok());
    }

    #[test]
    fn a_full_table_still_limits_new_names() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for i in 0..MAX_TRACKED_KEYS {
            fail(&limiter, &format!("junk{i}"), LOCAL, t0);
        }
        assert_eq!(limiter.len(), MAX_TRACKED_KEYS);
        let t1 = t0 + Duration::from_secs(1);
        for _ in 0..MAX_FAILURES {
            fail(&limiter, "target", LOCAL, t1);
        }
        assert!(limiter.reserve_at("target", LOCAL, t1).is_err());
        assert!(limiter.len() <= MAX_TRACKED_KEYS);
    }

    #[test]
    fn a_flood_of_new_names_never_evicts_a_running_block() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            fail(&limiter, "victim", LOCAL, t0);
        }
        assert!(limiter.reserve_at("victim", LOCAL, t0).is_err());
        // "victim" is now the oldest entry of the table: the flood must not push it out.
        let t1 = t0 + Duration::from_secs(1);
        for i in 0..MAX_TRACKED_KEYS * 2 {
            fail(&limiter, &format!("junk{i}"), LOCAL, t1);
        }
        assert!(limiter.len() <= MAX_TRACKED_KEYS);
        assert!(limiter.reserve_at("victim", LOCAL, t1).is_err());
    }

    #[test]
    fn a_flood_evicts_its_own_single_attempts_before_a_name_close_to_the_block() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES - 1 {
            fail(&limiter, "victim", LOCAL, t0);
        }
        let t1 = t0 + Duration::from_secs(1);
        for i in 0..MAX_TRACKED_KEYS * 2 {
            fail(&limiter, &format!("junk{i}"), LOCAL, t1);
        }
        // The count survived: one more wrong password blocks the name.
        fail(&limiter, "victim", LOCAL, t1);
        assert!(limiter.reserve_at("victim", LOCAL, t1).is_err());
    }

    #[test]
    fn a_table_full_of_running_blocks_refuses_new_names_without_counting_them() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for i in 0..MAX_TRACKED_KEYS {
            for _ in 0..MAX_FAILURES {
                fail(&limiter, &format!("blocked{i}"), LOCAL, t0);
            }
        }
        assert_eq!(limiter.len(), MAX_TRACKED_KEYS);
        assert!(limiter.reserve_at("newcomer", LOCAL, t0).is_err());
        assert_eq!(limiter.len(), MAX_TRACKED_KEYS);
        // Once the blocks expire, the table takes new names again.
        assert!(limiter.reserve_at("newcomer", LOCAL, t0 + WINDOW).is_ok());
    }

    #[test]
    fn an_expired_key_of_this_attempt_still_counts_as_a_new_slot() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        // `u:alice` is tracked, then its window runs out while the table fills with blocks.
        fail(&limiter, "alice", None, t0);
        let t1 = t0 + WINDOW / 2;
        for i in 0..MAX_TRACKED_KEYS - 1 {
            for _ in 0..MAX_FAILURES {
                fail(&limiter, &format!("blocked{i}"), LOCAL, t1);
            }
        }
        assert_eq!(limiter.len(), MAX_TRACKED_KEYS);
        // Clearing the expired `u:alice` frees one slot, but this attempt needs two.
        assert!(limiter.reserve_at("alice", REMOTE, t0 + WINDOW).is_err());
        assert!(limiter.len() <= MAX_TRACKED_KEYS);
    }

    #[test]
    fn the_retry_delay_covers_every_slot_the_attempt_needs() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            fail(&limiter, "early", LOCAL, t0);
        }
        for _ in 0..MAX_FAILURES {
            fail(&limiter, "second", LOCAL, t0 + Duration::from_secs(60));
        }
        let t1 = t0 + Duration::from_secs(10 * 60);
        for i in 0..MAX_TRACKED_KEYS - 2 {
            for _ in 0..MAX_FAILURES {
                fail(&limiter, &format!("blocked{i}"), LOCAL, t1);
            }
        }
        // A remote newcomer needs two slots (name and IP): it waits for the second block to
        // expire (6 min from now), not the first one (5 min).
        let wait = limiter
            .reserve_at("newcomer", REMOTE, t1)
            .expect_err("the table is full of running blocks");
        assert_eq!(wait, Duration::from_secs(6 * 60));
        assert!(
            limiter.reserve_at("newcomer", REMOTE, t1 + wait).is_ok(),
            "retrying after the announced delay must succeed"
        );
    }

    #[test]
    fn a_cancelled_attempt_frees_its_slot() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        let reservation = limiter.reserve_at("busy", REMOTE, t0).expect("free");
        assert_eq!(limiter.len(), 2);
        limiter.cancel(reservation);
        assert_eq!(limiter.len(), 0);
    }

    #[test]
    fn ipv4_mapped_peers_are_classified_like_ipv4() {
        let mapped = |v4: Ipv4Addr| Some(IpAddr::V6(v4.to_ipv6_mapped()));
        assert_eq!(
            keys("alice", mapped(Ipv4Addr::LOCALHOST)),
            vec!["u:alice".to_owned()],
            "a local proxy seen through [::] gets no shared IP key"
        );
        assert_eq!(
            keys("alice", mapped(Ipv4Addr::new(192, 168, 1, 9))),
            vec!["ip:192.168.1.9".to_owned()],
            "a LAN client seen through [::] skips the username key"
        );
    }

    #[test]
    fn long_usernames_are_keyed_by_a_short_digest() {
        let long = "a".repeat(64 * 1024);
        let key = username_key(&long);
        assert!(key.starts_with("u#") && key.len() < 64, "{key}");
        assert_eq!(key, username_key(&long.to_ascii_uppercase()));
        assert_eq!(
            username_key(&"b".repeat(64)),
            format!("u:{}", "b".repeat(64))
        );
    }

    #[test]
    fn a_cancelled_attempt_does_not_count() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES * 2 {
            let attempt = limiter
                .reserve_at("alice", REMOTE, t0)
                .expect("never blocked");
            limiter.cancel(attempt);
        }
        assert!(limiter.reserve_at("alice", REMOTE, t0).is_ok());
    }

    #[test]
    fn retry_message_rounds_up_to_minutes() {
        assert!(retry_message(Duration::from_secs(61)).contains("2 min"));
        assert!(retry_message(Duration::from_secs(1)).contains("1 min"));
    }
}
