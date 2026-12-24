//! Active Streams (`CAR-114`): who is watching what, how it is delivered, and whether the
//! server keeps up.
//!
//! Stream handlers do not call this module directly: they attach a [`StreamNote`] to their
//! response, and the [`observe`] middleware (which sees the client address, the request
//! headers and how long the answer took) hands it to [`ActiveStreams`]. Progress reports of
//! the Jellyfin apps and the heartbeat of the web player attach one too.
//!
//! Everything lives in memory and stays on the server (zero telemetry): a stream is
//! forgotten 90 s after its last request, and a server restart forgets them all. Each stream
//! keeps a bounded journal (the « Logs » window) and one measure every 5 s at most (the
//! « Graph » window), so a whole evening of watching fits in a few hundred kilobytes.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, USER_AGENT};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use caramel_streamer::remux::{AudioOutputCodec, HlsSession};
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;

/// A stream with no request and no report for this long has ended (player closed).
const STREAM_IDLE: Duration = Duration::from_secs(90);

/// A stopped stream stays refused this long, so the player cannot simply start again.
const STOP_BLOCK: Duration = Duration::from_secs(10 * 60);

/// At most one graph point per stream in this interval.
const SAMPLE_EVERY: Duration = Duration::from_secs(5);

/// Graph points kept per stream: 12 hours at one point every 5 s.
const MAX_SAMPLES: usize = 8_640;

/// Journal lines kept per stream; the oldest go first.
const MAX_EVENTS: usize = 2_000;

/// Streams followed at once; past this the oldest is forgotten.
const MAX_STREAMS: usize = 64;

/// Graph points and journal lines of every stream together stay under this (`CAR-351`,
/// chosen by Zouhair on 2026-12-14); each stream gets an equal share and drops its oldest
/// history first. Without it, 64 streams of 12 hours could hold about 64 MiB.
const HISTORY_BYTES: usize = 5 * 1024 * 1024;

/// Window over which the bitrate is measured.
const BITRATE_WINDOW: Duration = Duration::from_secs(20);

/// Under this many seconds ahead, the player is about to stop and buffer.
const LOW_BUFFER_SECS: f64 = 10.0;

/// Longest stop message kept, in characters.
pub const MAX_STOP_MESSAGE_CHARS: usize = 280;

/// File holding the « streams at once, per account » limit (0 = no limit).
const LIMIT_FILENAME: &str = "stream_limit";

/// What a stream handler tells the [`observe`] middleware about its answer.
#[derive(Clone)]
pub enum StreamNote {
    /// Bytes of a film: a Direct Play range, an HLS playlist, init or segment.
    Media {
        user_id: Uuid,
        user_name: String,
        /// The media item, when the handler knows it.
        item_id: Option<Uuid>,
        /// The media file played.
        file_id: Uuid,
        kind: MediaRequest,
    },
    /// Where the player is: a Jellyfin progress report or the web player's heartbeat.
    Position {
        user_id: Uuid,
        user_name: String,
        item_id: Uuid,
        position_secs: f64,
        paused: bool,
        /// Seconds the player already holds past the position (web player only).
        buffered_ahead_secs: Option<f64>,
        /// Subtitle track the player shows, `None` when the report does not say.
        subtitle: Option<SubtitleShown>,
        /// The player said it stopped.
        ended: bool,
    },
}

/// The kind of media request a [`StreamNote::Media`] answers.
#[derive(Clone)]
pub enum MediaRequest {
    /// Direct Play: the file as it is (or Dolby Vision P7 sent as 8.1 at the same size).
    Direct { dv_p7_to_81: bool },
    /// An HLS playlist or `init.mp4`.
    HlsSetup {
        session: Arc<HlsSession>,
        options: HlsOptionsNote,
    },
    /// An HLS media segment.
    HlsSegment {
        session: Arc<HlsSession>,
        options: HlsOptionsNote,
        index: u32,
    },
}

/// Request options of an HLS stream that change what the viewer gets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HlsOptionsNote {
    /// Dolby Vision handling (`p81`, `hdr10`…), `None` for the automatic choice.
    pub dv: Option<&'static str>,
    pub audio_track: Option<u32>,
}

/// The note of an HLS request: setup (playlist, `init.mp4`) or one media segment.
pub fn hls_request(
    session: &Arc<HlsSession>,
    options: HlsOptionsNote,
    segment: Option<u32>,
) -> MediaRequest {
    let session = Arc::clone(session);
    match segment {
        Some(index) => MediaRequest::HlsSegment {
            session,
            options,
            index,
        },
        None => MediaRequest::HlsSetup { session, options },
    }
}

/// Short label of a Dolby Vision request mode, `None` for the automatic choice.
pub fn dv_label(mode: crate::state::DvHlsMode) -> Option<&'static str> {
    use crate::state::DvHlsMode;
    match mode {
        DvHlsMode::Auto => None,
        DvHlsMode::Profile81 => Some("Dolby Vision 8.1"),
        DvHlsMode::Cm29 => Some("Dolby Vision CM 2.9"),
        DvHlsMode::StripToHdr10 => Some("HDR10 (Dolby Vision removed)"),
        DvHlsMode::Hdr10PlusToDv => Some("HDR10+ sent as Dolby Vision 8.1"),
        DvHlsMode::DvToHdr10Plus => Some("Dolby Vision sent as HDR10+"),
    }
}

/// What the middleware does with a noted response.
enum Verdict {
    Allow(Option<Arc<AtomicU64>>),
    Refuse(String),
}

/// Who and what a request comes from, read from its headers before the handler runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientHints {
    /// App name from the Jellyfin `MediaBrowser` header (`Infuse`, `Wholphin`).
    pub app: Option<String>,
    pub version: Option<String>,
    /// Device name the app gives (free text, `Living Room`).
    pub device: Option<String>,
    pub user_agent: Option<String>,
}

impl ClientHints {
    /// Reads the `MediaBrowser`/`Emby` authorization header and the `User-Agent`.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let mut hints = Self {
            user_agent: headers
                .get(USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(|ua| clip(ua.trim(), 300))
                .filter(|ua| !ua.is_empty()),
            ..Self::default()
        };
        let auth = ["x-emby-authorization", AUTHORIZATION.as_str()]
            .iter()
            .filter_map(|name| headers.get(*name).and_then(|v| v.to_str().ok()))
            .find(|v| {
                let scheme = v.split_whitespace().next().unwrap_or("");
                scheme.eq_ignore_ascii_case("mediabrowser") || scheme.eq_ignore_ascii_case("emby")
            });
        if let Some(auth) = auth {
            hints.app = mediabrowser_field(auth, "Client");
            hints.version = mediabrowser_field(auth, "Version");
            hints.device = mediabrowser_field(auth, "Device");
        }
        hints
    }

    fn is_richer_than(&self, other: &Self) -> bool {
        self.app.is_some() && other.app.is_none()
    }
}

/// One field of a `MediaBrowser Client="…", Device="…"` header, unquoted and short.
fn mediabrowser_field(header: &str, wanted: &str) -> Option<String> {
    let (_, params) = header.trim().split_once(char::is_whitespace)?;
    params.split(',').find_map(|pair| {
        let (key, raw) = pair.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case(wanted) {
            return None;
        }
        let value = raw.trim().trim_matches('"');
        // Apps percent-encode the device name (`Living%20Room`).
        let value = percent_decode(value);
        let value = clip(value.trim(), 80);
        (!value.is_empty()).then_some(value)
    })
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = raw.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn clip(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

/// The player app as shown on the page: `Wholphin 0.4.2`, `Caramel web · Chrome 143`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientView {
    pub app: String,
    pub version: Option<String>,
    pub device: Option<String>,
    /// Operating system guessed from the app name or the browser (no app sends it).
    pub os: Option<String>,
    /// `browser` when read from the browser's `User-Agent`, `detected` when guessed from the app.
    pub os_source: Option<&'static str>,
}

/// Describes the player from what its requests carry.
#[must_use]
pub fn describe_client(hints: &ClientHints) -> ClientView {
    let ua = hints.user_agent.as_deref().unwrap_or("");
    if let Some(app) = &hints.app {
        let os = os_from_app(app, hints.device.as_deref()).or_else(|| os_from_user_agent(ua));
        return ClientView {
            app: app.clone(),
            version: hints.version.clone(),
            device: hints.device.clone(),
            os_source: os.is_some().then_some("detected"),
            os,
        };
    }
    if let Some(browser) = browser_from_user_agent(ua) {
        let os = os_from_user_agent(ua);
        return ClientView {
            app: "Caramel web".to_owned(),
            version: Some(browser),
            device: None,
            os_source: os.is_some().then_some("browser"),
            os,
        };
    }
    // A player that is neither a Jellyfin app nor a browser (VLC, Kodi with a direct link).
    let app = ua
        .split(['/', ' '])
        .next()
        .filter(|s| !s.is_empty())
        .map_or_else(|| "Unknown player".to_owned(), |s| clip(s, 40));
    let os = os_from_user_agent(ua);
    ClientView {
        app,
        version: None,
        device: None,
        os_source: os.is_some().then_some("detected"),
        os,
    }
}

/// OS of the well-known Jellyfin apps, which do not say it.
fn os_from_app(app: &str, device: Option<&str>) -> Option<String> {
    let app = app.to_ascii_lowercase();
    let device = device.unwrap_or("").to_ascii_lowercase();
    let apple = || {
        if device.contains("apple tv") || device.contains("appletv") {
            Some("tvOS")
        } else if device.contains("ipad") {
            Some("iPadOS")
        } else if device.contains("iphone") {
            Some("iOS")
        } else if device.contains("mac") {
            Some("macOS")
        } else {
            None
        }
    };
    let os = if app.contains("infuse") || app.contains("swiftfin") {
        apple()
    } else if app.contains("wholphin") || app.contains("android tv") || app.contains("androidtv") {
        Some("Android TV")
    } else if app.contains("findroid") || app.contains("jellyfin android") {
        Some("Android")
    } else if app.contains("webos") || app.contains("moonfin") || app.contains("breezyfin") {
        Some("webOS")
    } else if app.contains("tizen") || app.contains("samsung") {
        Some("Tizen")
    } else if app.contains("roku") {
        Some("Roku")
    } else if app.contains("xbox") {
        Some("Xbox")
    } else {
        None
    };
    os.map(str::to_owned)
}

/// OS named by a `User-Agent`, most specific first.
fn os_from_user_agent(ua: &str) -> Option<String> {
    let lower = ua.to_ascii_lowercase();
    let os = if lower.contains("web0s") || lower.contains("webos") {
        "webOS"
    } else if lower.contains("tizen") {
        "Tizen"
    } else if lower.contains("appletv") || lower.contains("tvos") {
        "tvOS"
    } else if lower.contains("iphone") {
        "iOS"
    } else if lower.contains("ipad") {
        "iPadOS"
    } else if lower.contains("android") {
        if lower.contains(" tv") || lower.contains("aft") || lower.contains("bravia") {
            "Android TV"
        } else {
            "Android"
        }
    } else if lower.contains("cros") {
        "ChromeOS"
    } else if lower.contains("macintosh") || lower.contains("mac os x") {
        "macOS"
    } else if lower.contains("windows") {
        "Windows"
    } else if lower.contains("linux") {
        "Linux"
    } else {
        return None;
    };
    Some(os.to_owned())
}

/// `Chrome 143`, `Safari 26`, `Firefox 150`, `Edge 143` from a browser `User-Agent`.
fn browser_from_user_agent(ua: &str) -> Option<String> {
    if !ua.starts_with("Mozilla/") {
        return None;
    }
    let major = |marker: &str| {
        let rest = &ua[ua.find(marker)? + marker.len()..];
        let version: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!version.is_empty()).then_some(version)
    };
    if let Some(v) = major("Edg/") {
        Some(format!("Edge {v}"))
    } else if let Some(v) = major("Firefox/") {
        Some(format!("Firefox {v}"))
    } else if let Some(v) = major("Chrome/") {
        Some(format!("Chrome {v}"))
    } else if ua.contains("Safari/") {
        Some(major("Version/").map_or_else(|| "Safari".to_owned(), |v| format!("Safari {v}")))
    } else {
        Some("Browser".to_owned())
    }
}

/// Where the viewer is, from the address the server sees.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NetworkKind {
    ThisComputer,
    Local,
    Tailscale,
    Internet,
}

#[must_use]
pub fn network_kind(ip: IpAddr) -> NetworkKind {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            if v4.is_loopback() {
                NetworkKind::ThisComputer
            } else if a == 100 && (64..128).contains(&b) {
                NetworkKind::Tailscale
            } else if v4.is_private() || v4.is_link_local() {
                NetworkKind::Local
            } else {
                NetworkKind::Internet
            }
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            if v6.is_loopback() {
                NetworkKind::ThisComputer
            } else if v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0] {
                NetworkKind::Tailscale
            } else if (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 {
                NetworkKind::Local
            } else {
                NetworkKind::Internet
            }
        }
    }
}

/// How a stream reaches the player.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Delivery {
    Direct { dv_p7_to_81: bool },
    Hls(HlsDelivery),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HlsDelivery {
    options: HlsOptionsNote,
    audio_conversion: Option<AudioOutputCodec>,
    night_mode: bool,
    dts_core: bool,
    video_encoder: Option<&'static str>,
}

/// `dolbyVision` of a stream whose Dolby Vision 7 is rewritten as 8.1, the web page's `DV_P7_TO_81`.
const DV_P7_TO_81: &str = "p7-to-8.1";

/// The Dolby Vision handling Active Streams shows for an HLS stream (`CAR-333`): none for a
/// converted picture (plain H.264), the 7 → 8.1 rewrite whenever the session does it (also
/// when chosen on its own, without a `dv` request), else what the request asked for.
fn hls_dv_label(
    requested: Option<&'static str>,
    transcodes_video: bool,
    converts_dv_p7_to_81: bool,
) -> Option<&'static str> {
    if transcodes_video {
        None
    } else if converts_dv_p7_to_81 {
        Some(DV_P7_TO_81)
    } else {
        requested
    }
}

impl HlsDelivery {
    fn of(session: &HlsSession, options: &HlsOptionsNote) -> Self {
        let transcodes = session.transcodes_video();
        Self {
            options: HlsOptionsNote {
                dv: hls_dv_label(options.dv, transcodes, session.converts_dv_p7_to_81()),
                ..options.clone()
            },
            audio_conversion: session.output_audio_codec(),
            night_mode: session.is_night_mode(),
            dts_core: session.extracts_dts_core(),
            video_encoder: transcodes.then(|| session.video_encoder()).flatten(),
        }
    }
}

/// One line of a stream's journal.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StreamEvent {
    pub at: DateTime<Utc>,
    pub level: EventLevel,
    pub text: String,
    /// Extra detail shown dimmed after the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EventLevel {
    Info,
    Warning,
    Problem,
}

/// The subtitle track a player says it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleShown {
    /// No subtitles on screen.
    Off,
    /// The track's `stream_index` (Jellyfin apps: `SubtitleStreamIndex`).
    Index(i32),
    /// The track's id (Caramel web player).
    Track(Uuid),
}

impl SubtitleShown {
    /// A Jellyfin `SubtitleStreamIndex`: `-1` (or any negative) means none.
    #[must_use]
    pub fn from_jellyfin_index(index: i32) -> Self {
        if index < 0 {
            Self::Off
        } else {
            Self::Index(index)
        }
    }
}

/// One point of the « Graph » window.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StreamSample {
    pub at: DateTime<Utc>,
    pub position_secs: Option<f64>,
    pub buffer_ahead_secs: Option<f64>,
    pub preparation_speed: Option<f64>,
    pub bitrate_mbps: f64,
    pub segment: Option<u32>,
}

/// Bytes one journal line holds: the line itself and its texts.
fn event_bytes(event: &StreamEvent) -> usize {
    size_of::<StreamEvent>()
        + event.text.capacity()
        + event.detail.as_ref().map_or(0, String::capacity)
}

struct Stream {
    id: Uuid,
    user_id: Uuid,
    user_name: String,
    item_id: Uuid,
    file_id: Option<Uuid>,
    ip: IpAddr,
    hints: ClientHints,
    started_at: DateTime<Utc>,
    last_seen: Instant,
    delivery: Option<Delivery>,
    /// Last HLS session seen, for its segment times and preparation log.
    session: Option<Arc<HlsSession>>,
    /// Position reported by the player, and when.
    position: Option<(f64, Instant)>,
    paused: bool,
    /// What the web player says it holds past the position, and when.
    player_buffer: Option<(f64, Instant)>,
    /// Subtitle track the player last said it shows.
    subtitle: Option<SubtitleShown>,
    /// End (seconds of film) of the furthest HLS segment sent.
    served_until: Option<f64>,
    last_segment: Option<u32>,
    /// Segments asked for in the last minute, to notice a player asking again.
    recent_segments: VecDeque<(u32, Instant)>,
    bytes: Arc<AtomicU64>,
    /// `(time, total bytes)` points for the bitrate.
    byte_marks: VecDeque<(Instant, u64)>,
    events: VecDeque<StreamEvent>,
    /// Bytes held by `events`, counted as lines come and go.
    event_bytes: usize,
    samples: VecDeque<StreamSample>,
    last_sample: Option<Instant>,
    low_buffer: bool,
    slow_preparation: bool,
    /// Last preparation already written to the journal.
    logged_preparation: Option<Instant>,
}

impl Stream {
    fn new(
        user_id: Uuid,
        user_name: String,
        item_id: Uuid,
        ip: IpAddr,
        hints: ClientHints,
        now: Instant,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            user_id,
            user_name,
            item_id,
            file_id: None,
            ip,
            hints,
            started_at: Utc::now(),
            last_seen: now,
            delivery: None,
            session: None,
            position: None,
            paused: false,
            player_buffer: None,
            subtitle: None,
            served_until: None,
            last_segment: None,
            recent_segments: VecDeque::new(),
            bytes: Arc::new(AtomicU64::new(0)),
            byte_marks: VecDeque::new(),
            events: VecDeque::new(),
            event_bytes: 0,
            samples: VecDeque::new(),
            last_sample: None,
            low_buffer: false,
            slow_preparation: false,
            logged_preparation: None,
        }
    }

    fn log(&mut self, level: EventLevel, text: impl Into<String>, detail: Option<String>) {
        if self.events.len() >= MAX_EVENTS {
            self.drop_oldest_event();
        }
        let event = StreamEvent {
            at: Utc::now(),
            level,
            text: text.into(),
            detail,
        };
        self.event_bytes += event_bytes(&event);
        self.events.push_back(event);
    }

    fn drop_oldest_event(&mut self) {
        if let Some(event) = self.events.pop_front() {
            self.event_bytes = self.event_bytes.saturating_sub(event_bytes(&event));
        }
    }

    /// Bytes held by the graph points and the journal.
    fn history_bytes(&self) -> usize {
        self.samples.len() * size_of::<StreamSample>() + self.event_bytes
    }

    /// Drops the oldest graph points and journal lines, whichever is older, until the
    /// history holds at most `budget` bytes.
    fn trim_history(&mut self, budget: usize) {
        while self.history_bytes() > budget {
            let sample_first = match (self.samples.front(), self.events.front()) {
                (Some(sample), Some(event)) => sample.at <= event.at,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return,
            };
            if sample_first {
                self.samples.pop_front();
            } else {
                self.drop_oldest_event();
            }
        }
    }

    /// Position now: the last report plus the time since, unless paused.
    fn position_now(&self, now: Instant) -> Option<f64> {
        let (pos, at) = self.position?;
        if self.paused {
            return Some(pos);
        }
        let played = now.saturating_duration_since(at).as_secs_f64();
        let estimate = pos + played;
        // Never past what was sent: a player that stalls stops there.
        Some(
            self.served_until
                .map_or(estimate, |end| estimate.min(end.max(pos))),
        )
    }

    /// Seconds of film the player holds past its position.
    fn buffer_ahead(&self, now: Instant) -> Option<(f64, &'static str)> {
        if let Some((secs, at)) = self.player_buffer
            && now.saturating_duration_since(at) < Duration::from_secs(20)
        {
            return Some((secs.max(0.0), "player"));
        }
        let end = self.served_until?;
        let pos = self.position_now(now)?;
        Some(((end - pos).max(0.0), "server"))
    }

    /// Seconds of film prepared per second of work, over the recent segments.
    fn preparation_speed(&self, now: Instant) -> Option<f64> {
        let session = self.session.as_ref()?;
        let recent: Vec<_> = session
            .recent_preparations()
            .into_iter()
            .filter(|p| now.saturating_duration_since(p.finished_at) < Duration::from_secs(90))
            .collect();
        let tail = &recent[recent.len().saturating_sub(4)..];
        let media: f64 = tail.iter().map(|p| p.media_secs).sum();
        let work: f64 = tail.iter().map(|p| p.prep_secs).sum();
        (work > 0.0 && media > 0.0).then_some(media / work)
    }

    fn bitrate_mbps(&self, now: Instant) -> f64 {
        let total = self.bytes.load(Ordering::Relaxed);
        let Some(&(at, then)) = self
            .byte_marks
            .iter()
            .find(|(at, _)| now.saturating_duration_since(*at) <= BITRATE_WINDOW)
        else {
            return 0.0;
        };
        let secs = now.saturating_duration_since(at).as_secs_f64();
        if secs < 1.0 {
            return 0.0;
        }
        let bits = total.saturating_sub(then) as f64 * 8.0;
        bits / secs / 1_000_000.0
    }

    fn needs_preparation(&self) -> bool {
        matches!(self.delivery, Some(Delivery::Hls(_)))
    }

    /// Takes a graph point and notes a buffer or speed problem, at most every 5 s.
    fn tick(&mut self, now: Instant) {
        self.byte_marks
            .push_back((now, self.bytes.load(Ordering::Relaxed)));
        while self
            .byte_marks
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > BITRATE_WINDOW * 2)
        {
            self.byte_marks.pop_front();
        }
        self.log_new_preparations();
        if self
            .last_sample
            .is_some_and(|at| now.saturating_duration_since(at) < SAMPLE_EVERY)
        {
            return;
        }
        self.last_sample = Some(now);
        let buffer = self.buffer_ahead(now).map(|(secs, _)| secs);
        let speed = self.preparation_speed(now);
        if self.samples.len() >= MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(StreamSample {
            at: Utc::now(),
            position_secs: self.position_now(now),
            buffer_ahead_secs: buffer,
            preparation_speed: speed,
            bitrate_mbps: self.bitrate_mbps(now),
            segment: self.last_segment,
        });

        let low = buffer.is_some_and(|b| b < LOW_BUFFER_SECS) && !self.paused;
        if low && !self.low_buffer {
            self.log(
                EventLevel::Warning,
                format!("Buffer ahead fell below {LOW_BUFFER_SECS:.0} s"),
                buffer.map(|b| format!("{b:.0} s left")),
            );
        } else if !low && self.low_buffer {
            self.log(EventLevel::Info, "Buffer ahead back above 10 s", None);
        }
        self.low_buffer = low;

        let slow = speed.is_some_and(|s| s < 1.0);
        if slow && !self.slow_preparation {
            self.log(
                EventLevel::Problem,
                format!(
                    "Preparation is slower than the film ({:.1}×)",
                    speed.unwrap_or_default()
                ),
                Some("the player will run out of buffer".to_owned()),
            );
        } else if !slow && self.slow_preparation && speed.is_some() {
            self.log(
                EventLevel::Info,
                format!(
                    "Preparation keeps up again ({:.1}×)",
                    speed.unwrap_or_default()
                ),
                None,
            );
        }
        self.slow_preparation = slow;
    }

    /// Writes each segment prepared since the last look to the journal.
    fn log_new_preparations(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let fresh: Vec<_> = session
            .recent_preparations()
            .into_iter()
            .filter(|p| self.logged_preparation.is_none_or(|at| p.finished_at > at))
            .collect();
        for prep in fresh {
            self.logged_preparation = Some(prep.finished_at);
            let level = if prep.prep_secs > prep.media_secs {
                EventLevel::Warning
            } else {
                EventLevel::Info
            };
            let mut detail = format!("{:.1} s of film", prep.media_secs);
            if let Some(audio) = prep.audio_secs {
                detail.push_str(&format!(" · audio {audio:.1} s"));
            }
            if let Some(video) = prep.video_secs {
                detail.push_str(&format!(" · video {video:.1} s"));
            }
            self.log(
                level,
                format!("Segment {} prepared in {:.1} s", prep.index, prep.prep_secs),
                Some(detail),
            );
        }
    }
}

struct Blocked {
    user_id: Uuid,
    item_id: Uuid,
    ip: IpAddr,
    message: String,
    until: Instant,
}

#[derive(Default)]
struct Inner {
    streams: Vec<Stream>,
    blocked: Vec<Blocked>,
}

/// Every stream being watched right now.
#[derive(Default)]
pub struct ActiveStreams {
    inner: Mutex<Inner>,
    /// Streams at once per account (0 = no limit).
    limit_per_account: AtomicU32,
    /// File item of each media file id, so a segment request needs no database read.
    file_items: Mutex<HashMap<Uuid, Uuid>>,
}

impl ActiveStreams {
    /// Starts empty, with the limit saved in `data_dir`.
    #[must_use]
    pub fn load(data_dir: &Path) -> Self {
        let limit = std::fs::read_to_string(data_dir.join(LIMIT_FILENAME))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        Self {
            limit_per_account: AtomicU32::new(limit),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn limit_per_account(&self) -> u32 {
        self.limit_per_account.load(Ordering::Relaxed)
    }

    /// Saves the limit (0 = none) and applies it to streams that start from now on.
    pub fn set_limit_per_account(&self, data_dir: &Path, limit: u32) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let target = data_dir.join(LIMIT_FILENAME);
        let tmp = data_dir.join(format!("{LIMIT_FILENAME}.tmp-{}", std::process::id()));
        std::fs::write(&tmp, format!("{limit}\n"))?;
        std::fs::rename(&tmp, &target)?;
        self.limit_per_account.store(limit, Ordering::Relaxed);
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn cached_item(&self, file_id: Uuid) -> Option<Uuid> {
        self.file_items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&file_id)
            .copied()
    }

    fn remember_item(&self, file_id: Uuid, item_id: Uuid) {
        let mut map = self
            .file_items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if map.len() >= 1_024 {
            map.clear();
        }
        map.insert(file_id, item_id);
    }

    /// Forgets ended streams and expired blocks.
    fn prune(inner: &mut Inner, now: Instant) {
        inner
            .streams
            .retain(|s| now.saturating_duration_since(s.last_seen) < STREAM_IDLE);
        inner.blocked.retain(|b| b.until > now);
        let share = HISTORY_BYTES / inner.streams.len().max(1);
        for stream in &mut inner.streams {
            stream.trim_history(share);
        }
    }

    /// Hands a noted response to the stream it belongs to.
    #[expect(
        clippy::too_many_arguments,
        reason = "everything the middleware read about one request and its answer"
    )]
    fn record(
        &self,
        note: StreamNote,
        item_id: Uuid,
        hints: ClientHints,
        ip: IpAddr,
        failed: Option<u16>,
        is_head: bool,
        now: Instant,
    ) -> Verdict {
        let mut inner = self.lock();
        Self::prune(&mut inner, now);
        let (user_id, user_name) = match &note {
            StreamNote::Media {
                user_id, user_name, ..
            }
            | StreamNote::Position {
                user_id, user_name, ..
            } => (*user_id, user_name.clone()),
        };

        if let Some(block) = inner
            .blocked
            .iter()
            .find(|b| b.user_id == user_id && b.item_id == item_id && b.ip == ip)
        {
            return Verdict::Refuse(block.message.clone());
        }

        let position = inner
            .streams
            .iter()
            .position(|s| s.user_id == user_id && s.item_id == item_id && s.ip == ip);

        if let StreamNote::Position { ended: true, .. } = note {
            if let Some(i) = position {
                inner.streams.remove(i);
            }
            return Verdict::Allow(None);
        }
        // A probe (HEAD), an error or a position report does not start a stream: only
        // film bytes do, so a signed-in account cannot fill the page with made-up titles.
        if position.is_none()
            && (is_head || failed.is_some() || matches!(note, StreamNote::Position { .. }))
        {
            return Verdict::Allow(None);
        }

        let index = match position {
            Some(i) => i,
            None => {
                let limit = self.limit_per_account();
                let mine = inner
                    .streams
                    .iter()
                    .filter(|s| s.user_id == user_id)
                    .count();
                if limit > 0 && mine >= limit as usize {
                    return Verdict::Refuse(format!(
                        "This account is already watching on {mine} screen{}. Stop one to start another.",
                        if mine == 1 { "" } else { "s" }
                    ));
                }
                if inner.streams.len() >= MAX_STREAMS {
                    inner.streams.remove(0);
                }
                let client = describe_client(&hints);
                let mut stream =
                    Stream::new(user_id, user_name.clone(), item_id, ip, hints.clone(), now);
                stream.log(
                    EventLevel::Info,
                    format!("Playback started on {}", client.app),
                    Some(format!("{} · {}", network_label(network_kind(ip)), ip)),
                );
                for other in &mut inner.streams {
                    other.log(
                        EventLevel::Info,
                        format!("{user_name} started another stream"),
                        Some("the server is shared".to_owned()),
                    );
                }
                inner.streams.push(stream);
                inner.streams.len() - 1
            }
        };

        let stream = &mut inner.streams[index];
        stream.last_seen = now;
        if hints.is_richer_than(&stream.hints) {
            stream.hints = hints;
        }
        let counter = match note {
            StreamNote::Media { file_id, kind, .. } => {
                stream.file_id = Some(file_id);
                if let Some(status) = failed {
                    stream.log(
                        EventLevel::Problem,
                        format!("Request failed ({status})"),
                        None,
                    );
                    return Verdict::Allow(None);
                }
                record_media(stream, kind, is_head, now)
            }
            StreamNote::Position {
                position_secs,
                paused,
                buffered_ahead_secs,
                subtitle,
                ..
            } => {
                record_position(stream, position_secs, paused, buffered_ahead_secs, now);
                if subtitle.is_some() {
                    stream.subtitle = subtitle;
                }
                None
            }
        };
        stream.tick(now);
        Verdict::Allow(counter)
    }

    /// Stops a stream: its next requests are refused with `message` for 10 minutes.
    /// Returns `false` when no such stream is playing.
    pub fn stop(&self, stream_id: Uuid, message: Option<String>) -> bool {
        let mut inner = self.lock();
        let Some(i) = inner.streams.iter().position(|s| s.id == stream_id) else {
            return false;
        };
        let stream = inner.streams.remove(i);
        let message = message
            .map(|m| clip(m.trim(), MAX_STOP_MESSAGE_CHARS))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "The server's owner stopped this stream.".to_owned());
        inner.blocked.push(Blocked {
            user_id: stream.user_id,
            item_id: stream.item_id,
            ip: stream.ip,
            message,
            until: Instant::now() + STOP_BLOCK,
        });
        true
    }

    /// The streams playing now, with their health.
    #[must_use]
    pub fn snapshot(&self) -> Vec<StreamSnapshot> {
        let now = Instant::now();
        let mut inner = self.lock();
        Self::prune(&mut inner, now);
        inner
            .streams
            .iter_mut()
            .map(|s| {
                s.tick(now);
                StreamSnapshot::of(s, now)
            })
            .collect()
    }

    /// The journal of one stream, oldest first.
    #[must_use]
    pub fn events(&self, stream_id: Uuid) -> Option<Vec<StreamEvent>> {
        let now = Instant::now();
        let mut inner = self.lock();
        Self::prune(&mut inner, now);
        let stream = inner.streams.iter_mut().find(|s| s.id == stream_id)?;
        stream.tick(now);
        Some(stream.events.iter().cloned().collect())
    }

    /// The graph points of one stream since it started, with the stream itself.
    #[must_use]
    pub fn samples(&self, stream_id: Uuid) -> Option<(StreamSnapshot, Vec<StreamSample>)> {
        let now = Instant::now();
        let mut inner = self.lock();
        Self::prune(&mut inner, now);
        let stream = inner.streams.iter_mut().find(|s| s.id == stream_id)?;
        stream.tick(now);
        Some((
            StreamSnapshot::of(stream, now),
            stream.samples.iter().copied().collect(),
        ))
    }

    /// A refusal waiting for this viewer, if their stream was stopped.
    #[must_use]
    pub fn stop_message(&self, user_id: Uuid, item_id: Uuid, ip: IpAddr) -> Option<String> {
        let now = Instant::now();
        let mut inner = self.lock();
        Self::prune(&mut inner, now);
        inner
            .blocked
            .iter()
            .find(|b| b.user_id == user_id && b.item_id == item_id && b.ip == ip)
            .map(|b| b.message.clone())
    }
}

fn record_media(
    stream: &mut Stream,
    kind: MediaRequest,
    is_head: bool,
    now: Instant,
) -> Option<Arc<AtomicU64>> {
    match kind {
        MediaRequest::Direct { dv_p7_to_81 } => {
            let delivery = Delivery::Direct { dv_p7_to_81 };
            if stream.delivery.as_ref() != Some(&delivery) {
                stream.log(
                    EventLevel::Info,
                    "Direct play",
                    Some(if dv_p7_to_81 {
                        "file sent as is, Dolby Vision P7 sent as 8.1".to_owned()
                    } else {
                        "file sent as is".to_owned()
                    }),
                );
                stream.delivery = Some(delivery);
            }
            (!is_head).then(|| Arc::clone(&stream.bytes))
        }
        MediaRequest::HlsSetup { session, options } => {
            note_hls_delivery(stream, &session, &options);
            stream.session = Some(session);
            (!is_head).then(|| Arc::clone(&stream.bytes))
        }
        MediaRequest::HlsSegment {
            session,
            options,
            index,
        } => {
            note_hls_delivery(stream, &session, &options);
            if let Some(seg) = session.segments().get(index as usize) {
                let start = seg.start_ms as f64 / 1000.0;
                let end = seg.end_ms as f64 / 1000.0;
                let jump = stream
                    .last_segment
                    .is_some_and(|last| index > last.saturating_add(3) || index + 1 < last);
                if jump {
                    stream.log(
                        EventLevel::Info,
                        format!("Seek to {}", clock(start)),
                        Some(format!("segment {index}")),
                    );
                    stream.served_until = Some(end);
                } else {
                    stream.served_until = Some(stream.served_until.map_or(end, |old| old.max(end)));
                }
            }
            stream
                .recent_segments
                .retain(|(_, at)| now.saturating_duration_since(*at) < Duration::from_secs(60));
            if stream.recent_segments.iter().any(|(i, _)| *i == index) {
                stream.log(
                    EventLevel::Warning,
                    format!("Segment {index} asked again"),
                    Some("the player gave up waiting".to_owned()),
                );
            }
            stream.recent_segments.push_back((index, now));
            stream.last_segment = Some(index);
            stream.session = Some(session);
            (!is_head).then(|| Arc::clone(&stream.bytes))
        }
    }
}

fn note_hls_delivery(stream: &mut Stream, session: &HlsSession, options: &HlsOptionsNote) {
    let delivery = HlsDelivery::of(session, options);
    let changed = match &stream.delivery {
        Some(Delivery::Hls(old)) => *old != delivery,
        _ => true,
    };
    if !changed {
        return;
    }
    let previous_track = match &stream.delivery {
        Some(Delivery::Hls(old)) => Some(old.options.audio_track),
        _ => None,
    };
    if previous_track.is_some_and(|t| t != delivery.options.audio_track) {
        stream.log(
            EventLevel::Info,
            "Audio track changed",
            delivery.options.audio_track.map(|t| format!("track {t}")),
        );
    }
    let mut detail = Vec::new();
    if let Some(encoder) = delivery.video_encoder {
        detail.push(format!("video converted to H.264 ({encoder})"));
    } else {
        detail.push("video copied".to_owned());
    }
    match delivery.options.dv {
        Some(DV_P7_TO_81) => detail.push("Dolby Vision 7 sent as 8.1".to_owned()),
        Some(dv) => detail.push(format!("Dolby Vision mode {dv}")),
        None => {}
    }
    match delivery.audio_conversion {
        Some(codec) => detail.push(format!(
            "audio converted to {}{}",
            codec_label(codec),
            if delivery.night_mode {
                " (night mode)"
            } else {
                ""
            }
        )),
        None if delivery.dts_core => detail.push("audio: DTS core kept".to_owned()),
        None => detail.push("audio copied".to_owned()),
    }
    stream.log(
        EventLevel::Info,
        if delivery.video_encoder.is_some() {
            "Conversion (HLS)"
        } else {
            "Remux (HLS)"
        },
        Some(detail.join(", ")),
    );
    stream.delivery = Some(Delivery::Hls(delivery));
}

fn record_position(
    stream: &mut Stream,
    position_secs: f64,
    paused: bool,
    buffered_ahead_secs: Option<f64>,
    now: Instant,
) {
    let position_secs = position_secs.max(0.0);
    if let Some(expected) = stream.position_now(now)
        && (position_secs - expected).abs() > 30.0
    {
        stream.log(
            EventLevel::Info,
            format!("Seek to {}", clock(position_secs)),
            None,
        );
    }
    if paused != stream.paused && stream.position.is_some() {
        stream.log(
            EventLevel::Info,
            if paused { "Paused" } else { "Resumed" },
            Some(format!("at {}", clock(position_secs))),
        );
    }
    stream.paused = paused;
    stream.position = Some((position_secs, now));
    if let Some(ahead) = buffered_ahead_secs.filter(|s| s.is_finite()) {
        stream.player_buffer = Some((ahead, now));
    }
}

fn codec_label(codec: AudioOutputCodec) -> &'static str {
    match codec {
        AudioOutputCodec::Opus => "Opus",
        AudioOutputCodec::Aac => "AAC",
        AudioOutputCodec::Flac => "FLAC",
        AudioOutputCodec::Lpcm => "PCM",
    }
}

fn network_label(kind: NetworkKind) -> &'static str {
    match kind {
        NetworkKind::ThisComputer => "This computer",
        NetworkKind::Local => "Local network",
        NetworkKind::Tailscale => "Tailscale",
        NetworkKind::Internet => "Internet",
    }
}

/// `1:02:10` or `4:05`.
#[must_use]
pub fn clock(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A stream as the page shows it (item details are added by the route).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSnapshot {
    pub id: Uuid,
    pub user_id: Uuid,
    pub user_name: String,
    pub item_id: Uuid,
    #[serde(skip)]
    pub file_id: Option<Uuid>,
    pub started_at: DateTime<Utc>,
    pub client: ClientView,
    pub network: NetworkKind,
    pub address: String,
    pub delivery: DeliveryView,
    pub position_secs: Option<f64>,
    pub paused: bool,
    pub buffer_ahead_secs: Option<f64>,
    /// `player` (the web player says it) or `server` (worked out from what was sent).
    pub buffer_source: Option<&'static str>,
    pub preparation_speed: Option<f64>,
    pub bitrate_mbps: f64,
    /// Bytes of film sent since the start.
    pub sent_bytes: u64,
    /// Subtitle track the player says it shows, `None` when it never said (named by the
    /// route, which knows the file's tracks).
    #[serde(skip)]
    pub subtitle: Option<SubtitleShown>,
    pub falling_behind: bool,
    pub problems: usize,
}

/// How a stream is delivered, for the page.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryView {
    /// `direct`, `remux` or `conversion`; `None` before the first media request.
    pub mode: Option<&'static str>,
    pub video_converted_to: Option<String>,
    pub dolby_vision: Option<String>,
    pub audio_converted_to: Option<String>,
    pub night_mode: bool,
    pub dts_core: bool,
    pub audio_track: Option<u32>,
}

impl StreamSnapshot {
    fn of(s: &Stream, now: Instant) -> Self {
        let buffer = s.buffer_ahead(now);
        let speed = s.preparation_speed(now);
        let delivery = match &s.delivery {
            None => DeliveryView::default(),
            Some(Delivery::Direct { dv_p7_to_81 }) => DeliveryView {
                mode: Some("direct"),
                dolby_vision: dv_p7_to_81.then(|| DV_P7_TO_81.to_owned()),
                ..DeliveryView::default()
            },
            Some(Delivery::Hls(h)) => DeliveryView {
                mode: Some(if h.video_encoder.is_some() {
                    "conversion"
                } else {
                    "remux"
                }),
                video_converted_to: h.video_encoder.map(|e| format!("H.264 ({e})")),
                dolby_vision: h.options.dv.map(str::to_owned),
                audio_converted_to: h.audio_conversion.map(|c| codec_label(c).to_owned()),
                night_mode: h.night_mode,
                dts_core: h.dts_core,
                audio_track: h.options.audio_track,
            },
        };
        let falling_behind = !s.paused
            && (speed.is_some_and(|v| v < 1.0)
                || buffer.is_some_and(|(b, _)| b < LOW_BUFFER_SECS && s.needs_preparation()));
        Self {
            id: s.id,
            user_id: s.user_id,
            user_name: s.user_name.clone(),
            item_id: s.item_id,
            file_id: s.file_id,
            started_at: s.started_at,
            client: describe_client(&s.hints),
            network: network_kind(s.ip),
            address: s.ip.to_string(),
            delivery,
            position_secs: s.position_now(now),
            paused: s.paused,
            buffer_ahead_secs: buffer.map(|(b, _)| b),
            buffer_source: buffer.map(|(_, src)| src),
            preparation_speed: speed,
            bitrate_mbps: s.bitrate_mbps(now),
            sent_bytes: s.bytes.load(Ordering::Relaxed),
            subtitle: s.subtitle,
            falling_behind,
            problems: s
                .events
                .iter()
                .filter(|e| e.level != EventLevel::Info)
                .count(),
        }
    }
}

/// Axum middleware: hands each noted response to [`ActiveStreams`], counts the bytes it
/// sends, and answers a stopped (or over-the-limit) stream with its message instead.
pub async fn observe(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let hints = ClientHints::from_headers(request.headers());
    let ip = crate::auth::peer_ip(request.extensions());
    let is_head = request.method() == Method::HEAD;
    let mut response = next.run(request).await;
    let Some(note) = response.extensions_mut().remove::<StreamNote>() else {
        return response;
    };
    // Without the client address (tests, unusual listeners) streams cannot be told apart.
    let Some(ip) = ip else {
        return response;
    };
    let item_id = match &note {
        StreamNote::Position { item_id, .. } => *item_id,
        StreamNote::Media {
            item_id: Some(id), ..
        } => *id,
        StreamNote::Media { file_id, .. } => match state.streams.cached_item(*file_id) {
            Some(id) => id,
            None => match state.db.get_media_file(*file_id).await {
                Ok(Some(file)) => {
                    state.streams.remember_item(*file_id, file.media_item_id);
                    file.media_item_id
                }
                _ => *file_id,
            },
        },
    };
    if let StreamNote::Media {
        item_id: Some(item),
        file_id,
        ..
    } = &note
    {
        state.streams.remember_item(*file_id, *item);
    }
    let status = response.status();
    let failed = (status.is_client_error() || status.is_server_error()).then(|| status.as_u16());
    match state
        .streams
        .record(note, item_id, hints, ip, failed, is_head, Instant::now())
    {
        Verdict::Refuse(message) => {
            let mut err = ApiError::forbidden(message);
            err.code = "stream_stopped";
            err.into_response()
        }
        Verdict::Allow(Some(counter)) => {
            let (parts, body) = response.into_parts();
            let counted = Body::from_stream(CountingStream {
                inner: body.into_data_stream(),
                counter,
            });
            // The headers (Content-Length included) stay right: the bytes are only counted.
            Response::from_parts(parts, counted)
        }
        Verdict::Allow(None) => response,
    }
}

/// Counts the bytes of a response body as they are sent.
struct CountingStream {
    inner: axum::body::BodyDataStream,
    counter: Arc<AtomicU64>,
}

impl futures_core::Stream for CountingStream {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let polled = Pin::new(&mut self.inner).poll_next(cx);
        if let Poll::Ready(Some(Ok(chunk))) = &polled {
            self.counter.fetch_add(
                u64::try_from(chunk.len()).unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
        }
        polled
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use axum::http::HeaderValue;

    use super::*;

    fn lan() -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 168, 31, 42))
    }

    fn position(user: Uuid, item: Uuid, secs: f64) -> StreamNote {
        StreamNote::Position {
            user_id: user,
            user_name: "zouhair".to_owned(),
            item_id: item,
            position_secs: secs,
            paused: false,
            buffered_ahead_secs: Some(42.0),
            subtitle: None,
            ended: false,
        }
    }

    /// Film bytes sent to `user` for `item`: what starts a stream.
    fn play(streams: &ActiveStreams, user: Uuid, item: Uuid, now: Instant) -> Verdict {
        let note = StreamNote::Media {
            user_id: user,
            user_name: "zouhair".to_owned(),
            item_id: Some(item),
            file_id: item,
            kind: MediaRequest::Direct { dv_p7_to_81: false },
        };
        streams.record(note, item, ClientHints::default(), lan(), None, false, now)
    }

    #[test]
    fn reads_the_jellyfin_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-emby-authorization",
            HeaderValue::from_static(
                r#"MediaBrowser Client="Wholphin", Device="Bedroom%20TV", DeviceId="abc", Version="0.4.2", Token="secret""#,
            ),
        );
        let hints = ClientHints::from_headers(&headers);
        assert_eq!(hints.app.as_deref(), Some("Wholphin"));
        assert_eq!(hints.device.as_deref(), Some("Bedroom TV"));
        assert_eq!(hints.version.as_deref(), Some("0.4.2"));
        let view = describe_client(&hints);
        assert_eq!(view.os.as_deref(), Some("Android TV"));
        assert_eq!(view.os_source, Some("detected"));
    }

    #[test]
    fn describes_a_browser() {
        let hints = ClientHints {
            user_agent: Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36".to_owned(),
            ),
            ..ClientHints::default()
        };
        let view = describe_client(&hints);
        assert_eq!(view.app, "Caramel web");
        assert_eq!(view.version.as_deref(), Some("Chrome 143"));
        assert_eq!(view.os.as_deref(), Some("macOS"));
        assert_eq!(view.os_source, Some("browser"));
    }

    #[test]
    fn infuse_os_comes_from_the_device_name() {
        let hints = ClientHints {
            app: Some("Infuse-Direct".to_owned()),
            device: Some("Apple TV".to_owned()),
            ..ClientHints::default()
        };
        assert_eq!(describe_client(&hints).os.as_deref(), Some("tvOS"));
    }

    #[test]
    fn tells_networks_apart() {
        assert_eq!(network_kind(lan()), NetworkKind::Local);
        assert_eq!(
            network_kind(IpAddr::V4(Ipv4Addr::new(100, 101, 2, 3))),
            NetworkKind::Tailscale
        );
        assert_eq!(
            network_kind(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            NetworkKind::ThisComputer
        );
        assert_eq!(
            network_kind(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))),
            NetworkKind::Internet
        );
    }

    #[test]
    fn a_report_starts_a_stream_and_stop_refuses_it() {
        let streams = ActiveStreams::default();
        let (user, item) = (Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        assert!(matches!(
            play(&streams, user, item, now),
            Verdict::Allow(Some(_))
        ));
        let verdict = streams.record(
            position(user, item, 120.0),
            item,
            ClientHints::default(),
            lan(),
            None,
            false,
            now,
        );
        assert!(matches!(verdict, Verdict::Allow(None)));
        let snap = streams.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].buffer_ahead_secs, Some(42.0));
        assert_eq!(snap[0].buffer_source, Some("player"));

        assert!(streams.stop(snap[0].id, Some("Time for bed".to_owned())));
        assert!(streams.snapshot().is_empty());
        let verdict = streams.record(
            position(user, item, 130.0),
            item,
            ClientHints::default(),
            lan(),
            None,
            false,
            now,
        );
        assert!(matches!(verdict, Verdict::Refuse(ref m) if m == "Time for bed"));
        assert_eq!(
            streams.stop_message(user, item, lan()).as_deref(),
            Some("Time for bed")
        );
        // Someone else on the same title is not affected.
        let other = IpAddr::V4(Ipv4Addr::new(192, 168, 31, 20));
        assert!(streams.stop_message(user, item, other).is_none());
    }

    #[test]
    fn the_limit_refuses_one_stream_too_many() {
        let streams = ActiveStreams::default();
        streams.limit_per_account.store(1, Ordering::Relaxed);
        let user = Uuid::new_v4();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        let first = play(&streams, user, a, now);
        assert!(matches!(first, Verdict::Allow(_)));
        let second = play(&streams, user, b, now);
        assert!(matches!(second, Verdict::Refuse(_)));
        // Another account is not limited by this one.
        let third = play(&streams, Uuid::new_v4(), b, now);
        assert!(matches!(third, Verdict::Allow(_)));
    }

    #[test]
    fn a_probe_or_an_error_does_not_start_a_stream() {
        let streams = ActiveStreams::default();
        let (user, item) = (Uuid::new_v4(), Uuid::new_v4());
        let note = StreamNote::Media {
            user_id: user,
            user_name: "z".to_owned(),
            item_id: Some(item),
            file_id: item,
            kind: MediaRequest::Direct { dv_p7_to_81: false },
        };
        let now = Instant::now();
        streams.record(
            note.clone(),
            item,
            ClientHints::default(),
            lan(),
            None,
            true,
            now,
        );
        streams.record(
            note,
            item,
            ClientHints::default(),
            lan(),
            Some(404),
            false,
            now,
        );
        // A progress report or a heartbeat for a title no film bytes went to: nothing either.
        streams.record(
            position(user, item, 10.0),
            item,
            ClientHints::default(),
            lan(),
            None,
            false,
            now,
        );
        assert!(streams.snapshot().is_empty());
    }

    #[test]
    fn stopped_report_ends_the_stream() {
        let streams = ActiveStreams::default();
        let (user, item) = (Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        play(&streams, user, item, now);
        streams.record(
            position(user, item, 10.0),
            item,
            ClientHints::default(),
            lan(),
            None,
            false,
            now,
        );
        let ended = StreamNote::Position {
            user_id: user,
            user_name: "z".to_owned(),
            item_id: item,
            position_secs: 20.0,
            paused: false,
            buffered_ahead_secs: None,
            subtitle: None,
            ended: true,
        };
        assert_eq!(streams.snapshot().len(), 1);
        streams.record(ended, item, ClientHints::default(), lan(), None, false, now);
        assert!(streams.snapshot().is_empty());
    }

    #[test]
    fn keeps_the_subtitle_track_the_player_names() {
        let streams = ActiveStreams::default();
        let (user, item) = (Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        play(&streams, user, item, now);
        assert_eq!(streams.snapshot()[0].subtitle, None);
        let report = |shown: Option<SubtitleShown>| {
            let mut note = position(user, item, 10.0);
            if let StreamNote::Position { subtitle, .. } = &mut note {
                *subtitle = shown;
            }
            streams.record(note, item, ClientHints::default(), lan(), None, false, now);
        };
        report(Some(SubtitleShown::from_jellyfin_index(3)));
        assert_eq!(
            streams.snapshot()[0].subtitle,
            Some(SubtitleShown::Index(3))
        );
        report(Some(SubtitleShown::from_jellyfin_index(-1)));
        assert_eq!(streams.snapshot()[0].subtitle, Some(SubtitleShown::Off));
        // A report that does not say keeps what the player said last.
        report(None);
        assert_eq!(streams.snapshot()[0].subtitle, Some(SubtitleShown::Off));
    }

    #[test]
    fn samples_are_spaced_and_seeks_logged() {
        let streams = ActiveStreams::default();
        let (user, item) = (Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        play(&streams, user, item, t0);
        for (i, secs) in [(0u64, 10.0), (2, 12.0), (6, 16.0), (12, 600.0)] {
            streams.record(
                position(user, item, secs),
                item,
                ClientHints::default(),
                lan(),
                None,
                false,
                t0 + Duration::from_secs(i),
            );
        }
        let id = streams.snapshot()[0].id;
        let events = streams.events(id).unwrap_or_default();
        assert!(events.iter().any(|e| e.text == "Seek to 10:00"));
        let (_, samples) = streams.samples(id).unwrap_or_else(|| panic!("stream"));
        // t=0, t=6, t=12 (t=2 is too close); `samples()` itself may add one more.
        assert!((3..=4).contains(&samples.len()), "{}", samples.len());
    }

    #[test]
    fn the_history_keeps_to_its_byte_share_dropping_the_oldest_first() {
        let mut stream = Stream::new(
            Uuid::new_v4(),
            "nora".to_owned(),
            Uuid::new_v4(),
            lan(),
            ClientHints::default(),
            Instant::now(),
        );
        let start = Utc::now() - chrono::Duration::hours(1);
        for i in 0..1_000 {
            stream.samples.push_back(StreamSample {
                at: start + chrono::Duration::seconds(i),
                position_secs: None,
                buffer_ahead_secs: None,
                preparation_speed: None,
                bitrate_mbps: 0.0,
                segment: None,
            });
        }
        stream.log(EventLevel::Info, "a line written after every point", None);
        let full = stream.history_bytes();
        let budget = full / 2;
        stream.trim_history(budget);
        assert!(stream.history_bytes() <= budget);
        assert_eq!(stream.events.len(), 1, "the newest line stays");
        assert!(
            stream.samples.front().is_some_and(|s| s.at > start),
            "the oldest points went first"
        );
        stream.trim_history(0);
        assert_eq!(
            (
                stream.samples.len(),
                stream.events.len(),
                stream.history_bytes()
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn every_stream_gets_an_equal_share_of_the_history_budget() {
        let streams = ActiveStreams::default();
        let item = Uuid::new_v4();
        let t0 = Instant::now();
        for _ in 0..4 {
            play(&streams, Uuid::new_v4(), item, t0);
        }
        {
            let mut inner = streams.lock();
            for stream in &mut inner.streams {
                // 2 000 lines of 1 kB: about 2 MiB per stream, 8 MiB for the four.
                for _ in 0..MAX_EVENTS {
                    stream.log(EventLevel::Info, "x".repeat(1_000), None);
                }
            }
        }
        let _ = streams.snapshot();
        let inner = streams.lock();
        assert_eq!(inner.streams.len(), 4);
        let total: usize = inner.streams.iter().map(Stream::history_bytes).sum();
        assert!(total <= HISTORY_BYTES, "{total}");
    }

    #[test]
    fn clock_reads_like_a_player() {
        assert_eq!(clock(245.0), "4:05");
        assert_eq!(clock(3730.0), "1:02:10");
    }

    #[test]
    fn the_limit_is_saved() {
        let dir = std::env::temp_dir().join(format!("caramel-limit-{}", Uuid::new_v4()));
        let streams = ActiveStreams::load(&dir);
        assert_eq!(streams.limit_per_account(), 0);
        streams
            .set_limit_per_account(&dir, 2)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ActiveStreams::load(&dir).limit_per_account(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hls_dolby_vision_label_says_what_the_viewer_gets() {
        // Chosen on its own, without a `dv` request: still shown (CAR-333).
        assert_eq!(hls_dv_label(None, false, true), Some(DV_P7_TO_81));
        assert_eq!(
            hls_dv_label(Some("Dolby Vision 8.1"), false, true),
            Some(DV_P7_TO_81)
        );
        // A converted picture is plain H.264: no Dolby Vision to name.
        assert_eq!(hls_dv_label(Some("Dolby Vision 8.1"), true, false), None);
        assert_eq!(
            hls_dv_label(Some("HDR10 (Dolby Vision removed)"), false, false),
            Some("HDR10 (Dolby Vision removed)")
        );
        assert_eq!(hls_dv_label(None, false, false), None);
    }
}
