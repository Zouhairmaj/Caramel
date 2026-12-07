//! Brute-force protection for password sign-in (web `/api/v1/auth/login` and Jellyfin
//! `/Users/AuthenticateByName`).
//!
//! Failed attempts are counted per username and per client IP. After
//! [`MAX_FAILURES`] failures inside [`WINDOW`], further attempts for that key are refused
//! until the window ends, without checking the password. A success clears the username's
//! counter. State lives in memory only: a restart forgets it, which is fine for a home server.
//!
//! The IP key is skipped for loopback peers: behind a local reverse proxy (Tailscale
//! Funnel, Caddy…) every request comes from 127.0.0.1, and blocking that address would
//! lock everyone out. The username key still applies there.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Failures allowed per key inside one [`WINDOW`].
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

/// Keys for one sign-in attempt.
fn keys(username: &str, ip: Option<IpAddr>) -> Vec<String> {
    let mut out = vec![format!("u:{}", username.trim().to_lowercase())];
    if let Some(ip) = ip.filter(|ip| !ip.is_loopback()) {
        out.push(format!("ip:{ip}"));
    }
    out
}

impl LoginLimiter {
    /// `Some(wait)` when this attempt must be refused, with the time left before retrying.
    pub fn check(&self, username: &str, ip: Option<IpAddr>) -> Option<Duration> {
        self.check_at(username, ip, Instant::now())
    }

    /// Record a failed attempt.
    pub fn record_failure(&self, username: &str, ip: Option<IpAddr>) {
        self.record_failure_at(username, ip, Instant::now());
    }

    /// Record a successful sign-in: the username's counter starts over.
    pub fn record_success(&self, username: &str) {
        let key = format!("u:{}", username.trim().to_lowercase());
        if let Ok(mut map) = self.entries.lock() {
            map.remove(&key);
        }
    }

    fn check_at(&self, username: &str, ip: Option<IpAddr>, now: Instant) -> Option<Duration> {
        let map = self.entries.lock().ok()?;
        keys(username, ip)
            .iter()
            .filter_map(|key| map.get(key))
            .filter(|a| a.failures >= MAX_FAILURES)
            .filter_map(|a| (a.window_start + WINDOW).checked_duration_since(now))
            .filter(|wait| !wait.is_zero())
            .max()
    }

    fn record_failure_at(&self, username: &str, ip: Option<IpAddr>, now: Instant) {
        let Ok(mut map) = self.entries.lock() else {
            return;
        };
        if map.len() >= MAX_TRACKED_KEYS {
            map.retain(|_, a| now.duration_since(a.window_start) < WINDOW);
        }
        for key in keys(username, ip) {
            if !map.contains_key(&key) && map.len() >= MAX_TRACKED_KEYS {
                continue;
            }
            let entry = map.entry(key).or_insert(Attempts {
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
    use std::net::Ipv4Addr;

    const REMOTE: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)));
    const LOCAL: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));

    #[test]
    fn blocks_a_username_after_max_failures_then_releases_it() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            assert!(limiter.check_at("Alice", LOCAL, t0).is_none());
            limiter.record_failure_at("Alice", LOCAL, t0);
        }
        assert!(
            limiter.check_at("alice", LOCAL, t0).is_some(),
            "case-insensitive"
        );
        assert!(
            limiter.check_at("bob", LOCAL, t0).is_none(),
            "loopback IP not blocked"
        );
        assert!(limiter.check_at("alice", LOCAL, t0 + WINDOW).is_none());
    }

    #[test]
    fn blocks_a_remote_ip_across_usernames() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for i in 0..MAX_FAILURES {
            limiter.record_failure_at(&format!("user{i}"), REMOTE, t0);
        }
        assert!(limiter.check_at("someone-else", REMOTE, t0).is_some());
        assert!(limiter.check_at("someone-else", None, t0).is_none());
    }

    #[test]
    fn success_clears_the_username_counter() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES - 1 {
            limiter.record_failure_at("carol", None, t0);
        }
        limiter.record_success("carol");
        limiter.record_failure_at("carol", None, t0);
        assert!(limiter.check_at("carol", None, t0).is_none());
    }

    #[test]
    fn retry_message_rounds_up_to_minutes() {
        assert!(retry_message(Duration::from_secs(61)).contains("2 min"));
        assert!(retry_message(Duration::from_secs(1)).contains("1 min"));
    }
}
