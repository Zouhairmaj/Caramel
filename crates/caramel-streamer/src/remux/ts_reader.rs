//! MPEG transport streams (`.ts`, `.mts`, `.m2ts`) for on-the-fly HLS remuxing (`CAR-104`).
//!
//! A transport stream has no index: no list of key frames with their places in the file, no
//! sample table. Reading the whole file to build one would take minutes on a NAS for a long
//! recording, so the index here is only a grid of times ([`TsIndex::cues`], one per second):
//! the HLS session groups them into segments as it does with Matroska `Cues`.
//!
//! To read the frames of a time window, the reader looks for a place in the file a little
//! before it: a few small reads at places guessed from the timestamps already seen (bisection
//! by interpolation), each remembered for the next windows. It then reads the packets in
//! order from there. A window's video starts at its last key frame at or before the window's
//! start and stops at its last key frame at or before its end; its audio is the frames whose
//! time falls inside the window. Consecutive windows therefore join exactly, wherever the
//! reading started. A window gives an error rather than frames of another time when no key
//! frame shows up until well past its end (`KEY_WAIT_NS`) or when the most bytes one window
//! may read run out before it starts.
//!
//! The frames are returned as [`MkvFrame`]s (video turned from Annex B into 4-byte NAL
//! lengths, ADTS headers removed from AAC) and the tracks as [`MkvTrack`]s, so the fMP4
//! writer, the audio conversion and the video transcoder work unchanged.
//!
//! MPEG audio (Layer II in most DVB recordings, also Layer I and MP3) and Blu-ray LPCM are cut
//! into frames here and converted to Opus by the HLS session, like DTS and TrueHD. AAC in LATM
//! (HD channels in DVB-T2) is unpacked into the same access units as AAC in ADTS (`CAR-379`).
//!
//! Not handled yet: timestamps that restart in the middle of the file (a recording across a
//! programme change). Subtitle streams are read apart ([`TsIndex::read_subtitle`]).

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use caramel_probe::disc_film::MediaReader;
use caramel_probe::es::{VideoParams, video_params};
use caramel_probe::latm::{self, StreamMux};
use caramel_probe::ts::{self, Layout, PTS_MASK, Program, SubtitlePages};

use crate::remux::dts;
use crate::remux::mkv_reader::{CueEntry, MkvCodec, MkvFrame, MkvTrack, charge_window_frame};

/// Spacing of the time grid given as cues; the HLS session joins them into ~4 s segments.
const CUE_STEP_MS: u64 = 1_000;
/// How long before a window the reading starts, tried in turn: the window's video begins at its
/// last key frame at or before the window's start, which a long GOP puts further back. `None`
/// is the start of the file.
const LEADS_MS: [Option<u64>; 4] = [Some(3_000), Some(12_000), Some(60_000), None];
/// Bytes read at each guessed place while looking for a timestamp.
const PROBE_BYTES: u64 = if cfg!(test) { 64 * 1024 } else { 1024 * 1024 };
/// A guess this close (in bytes) to the place before the window is close enough.
const CLOSE_ENOUGH_BYTES: u64 = if cfg!(test) {
    128 * 1024
} else {
    4 * 1024 * 1024
};
/// Most guesses for one place.
const MAX_GUESSES: usize = 24;
/// Most bytes read for one window: a window of a few seconds is a few MB even at Blu-ray
/// rates, so this only stops a damaged file from being read to its end.
const MAX_WINDOW_BYTES: u64 = 1024 * 1024 * 1024;
/// After the video of the window is complete, audio is read this much further at most.
const AUDIO_TAIL_BYTES: u64 = 16 * 1024 * 1024;
/// The video is read this far past the window's end, at most, while it waits for a key frame:
/// a recording without one (or with key frames further apart) stops there instead of reading
/// up to `MAX_WINDOW_BYTES`.
const KEY_WAIT_NS: u64 = 10_000_000_000;
/// Most remembered places of a file.
const MAX_ANCHORS: usize = 4096;
/// Packets read at a time.
const CHUNK_PACKETS: usize = 1024;
/// Largest elementary stream unit kept (one picture of a 4K Blu-ray is a few MB).
const MAX_PES_BYTES: usize = 32 * 1024 * 1024;
/// How far before a window its subtitle stream is read.
const SUBTITLE_LEAD_MS: u64 = 15_000;
/// How far after a window its subtitle stream is read.
const SUBTITLE_TAIL_MS: u64 = 15_000;
/// Most bytes of the file read for one window of subtitles: ten minutes at 50 Mbit/s.
const MAX_SUBTITLE_WINDOW_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Most bytes of a subtitle stream kept for one window (a dense PGS track is a few MB).
const MAX_SUBTITLE_BYTES: usize = 64 * 1024 * 1024;
/// 90 kHz ticks per millisecond.
const TICKS_PER_MS: u64 = 90;
/// Timestamps this far past `start_pts` count as before the start (the clock wrapped back), or
/// an hour past the end of a recording that lasts longer than this.
const NEGATIVE: u64 = 1 << 32;
const HOUR_MS: u64 = 3_600_000;

/// How one track's elementary stream is cut into frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    H264,
    Hevc,
    Mpeg2,
    Adts,
    Ac3,
    /// A Blu-ray TrueHD stream, whose AC-3 frames are taken and the TrueHD units dropped.
    Ac3InTrueHd,
    Dts,
    /// MPEG audio of this layer (1, 2 or 3).
    MpegAudio(u8),
    /// AAC in LATM / LOAS.
    Latm,
    /// Blu-ray LPCM: a 4-byte header, then big-endian samples.
    BlurayLpcm,
}

/// One track of the index.
#[derive(Debug, Clone)]
struct TsTrack {
    pid: u16,
    stream_index: u32,
    kind: TrackKind,
    framing: Framing,
    /// LATM: the configuration at the start of the file, for a reading that begins between
    /// two of them.
    latm: Option<StreamMux>,
}

/// A subtitle stream, read apart from the frames of [`TsIndex::read_frames`].
#[derive(Debug, Clone)]
pub struct TsSubtitle {
    pid: u16,
    /// The probe's codec name (`pgs`, `dvb_subtitle`, `dvb_teletext`…).
    pub codec: String,
    pub language: Option<String>,
    pub pages: Option<SubtitlePages>,
}

/// The index of a transport stream: its tracks and a time grid.
#[derive(Debug)]
pub struct TsIndex {
    pub file_size: u64,
    pub duration_ms: u64,
    pub tracks: Vec<MkvTrack>,
    /// One cue every `CUE_STEP_MS`; `cluster_offset` is 0, places are found when reading.
    pub cues: Vec<CueEntry>,
    layout: Layout,
    start_pts: u64,
    /// See [`NEGATIVE`].
    before_start: u64,
    streams: Vec<TsTrack>,
    /// The subtitle streams, in the scanner's order.
    pub subtitles: Vec<TsSubtitle>,
    /// The PID whose timestamps place a byte offset in time (the video, else the first audio).
    clock_pid: u16,
    /// Places already seen: time in ms of the clock PID → offset of the packet.
    anchors: Mutex<BTreeMap<u64, u64>>,
}

/// Whether the file is a transport stream (three sync bytes one packet apart).
#[must_use]
pub fn looks_like_ts(path: &Path) -> bool {
    let Ok(mut file) = MediaReader::open(path) else {
        return false;
    };
    let mut head = [0_u8; 3 * 192 + 4];
    let Ok(got) = ts::read_full(&mut file, &mut head) else {
        return false;
    };
    ts::layout_of(&head[..got]).is_some()
}

impl TsIndex {
    /// Reads the tables, the stream headers and the last timestamps of `path`.
    pub fn open(path: &Path) -> CaramelResult<Self> {
        let mut file = MediaReader::open(path)?;
        let file_size = file.size()?;
        let mut program = ts::read_program(&mut file, file_size)?;
        if let MediaReader::Disc(disc) = &file {
            // In the order of the probe, whose tracks the players choose from.
            disc.film().add_later_subtitles(&mut program);
        }
        Self::from_program(&program, file_size)
    }

    fn from_program(program: &Program, file_size: u64) -> CaramelResult<Self> {
        let start_pts = program.start_pts.ok_or_else(|| {
            CaramelError::Validation("transport stream without timestamps".into())
        })?;
        // Without it, the whole recording would be one HLS segment.
        let duration_ms = program
            .duration_seconds
            .map(|s| (s * 1000.0).round() as u64)
            .ok_or_else(|| CaramelError::Validation("transport stream of unknown length".into()))?;

        let mut tracks = Vec::new();
        let mut streams = Vec::new();
        let subtitles = program
            .tracks
            .iter()
            .filter(|t| t.track.kind == TrackKind::Subtitle)
            .map(|t| TsSubtitle {
                pid: t.pid,
                codec: t.track.codec.clone(),
                language: t.track.language.clone(),
                pages: t.pages,
            })
            .collect();
        let (mut first_video, mut first_audio) = (true, true);
        for item in &program.tracks {
            let probed = &item.track;
            let Some((framing, mkv)) = track_of(probed.codec.as_str(), &item.head) else {
                continue;
            };
            let stream_index = u32::try_from(probed.stream_index).unwrap_or(u32::MAX);
            let kind = probed.kind;
            let is_default = match kind {
                TrackKind::Video => std::mem::take(&mut first_video),
                TrackKind::Audio => std::mem::take(&mut first_audio),
                TrackKind::Subtitle => false,
            };
            tracks.push(MkvTrack {
                track_number: u64::from(item.pid),
                kind,
                is_default,
                language: probed.language.clone(),
                ..mkv
            });
            streams.push(TsTrack {
                pid: item.pid,
                stream_index,
                kind,
                framing,
                latm: (framing == Framing::Latm)
                    .then(|| latm::first_mux(&item.head))
                    .flatten(),
            });
        }
        let clock_pid = streams
            .iter()
            .find(|s| s.kind == TrackKind::Video)
            .or_else(|| streams.first())
            .map(|s| s.pid)
            .ok_or_else(|| {
                CaramelError::Validation("transport stream without a playable track".into())
            })?;
        let clock_track = u64::from(clock_pid);
        let cues = (0..=duration_ms / CUE_STEP_MS)
            .map(|i| CueEntry {
                timestamp_ms: i * CUE_STEP_MS,
                cluster_offset: 0,
                track_number: clock_track,
            })
            .collect();
        let mut anchors = BTreeMap::new();
        anchors.insert(0, 0);
        Ok(Self {
            file_size,
            duration_ms,
            tracks,
            cues,
            layout: program.layout,
            start_pts,
            before_start: NEGATIVE.max((duration_ms + HOUR_MS) * TICKS_PER_MS),
            streams,
            subtitles,
            clock_pid,
            anchors: Mutex::new(anchors),
        })
    }

    /// The track the scanner listed at `stream_index`, when it can be played.
    pub fn track_by_stream_index(&self, stream_index: u32) -> Option<&MkvTrack> {
        self.streams
            .iter()
            .position(|s| s.stream_index == stream_index)
            .and_then(|i| self.tracks.get(i))
    }

    /// The video track to play: the first one the fMP4 writer takes as is, else the first
    /// one (the transcoder converts it).
    pub fn primary_video_track(&self) -> Option<&MkvTrack> {
        let video = || self.tracks.iter().filter(|t| t.kind == TrackKind::Video);
        video()
            .find(|t| t.codec.is_fmp4_compatible())
            .or_else(|| video().next())
    }

    /// The audio track to play: the first one the fMP4 writer takes as is, else the first one
    /// the server converts (DTS, MPEG audio, LPCM), or a TrueHD track's AC-3 core. A TrueHD
    /// track comes after the tracks played as is, as in a Matroska file, where it is converted:
    /// the players guess the default from the codec names.
    pub fn primary_audio_track_with_options(
        &self,
        dts_core_passthrough: bool,
        night_mode: bool,
    ) -> Option<&MkvTrack> {
        let audio = || {
            self.streams
                .iter()
                .zip(&self.tracks)
                .filter(|(_, t)| t.kind == TrackKind::Audio)
        };
        if night_mode
            && let Some((_, track)) = audio().find(|(_, t)| t.codec.is_night_mode_decodable())
        {
            return Some(track);
        }
        let core = |s: &TsTrack| s.framing == Framing::Ac3InTrueHd;
        audio()
            .find(|(s, t)| !core(s) && t.codec.is_fmp4_compatible_with_dts(dts_core_passthrough))
            .or_else(|| audio().next())
            .map(|(_, t)| t)
    }

    /// Milliseconds from the start of the file of a 90 kHz timestamp; `None` before it.
    fn ms_of(&self, pts: u64) -> Option<u64> {
        let ticks = pts.wrapping_sub(self.start_pts) & PTS_MASK;
        (ticks < self.before_start).then_some(ticks / TICKS_PER_MS)
    }

    fn ns_of(&self, pts: u64) -> Option<u64> {
        let ticks = pts.wrapping_sub(self.start_pts) & PTS_MASK;
        (ticks < self.before_start).then(|| ticks * 100_000 / 9)
    }

    fn remember(&self, ms: u64, offset: u64) {
        // The first offset seen for a millisecond stays: it is the earliest packet of it,
        // and the (0, 0) start of the file is never moved.
        if let Ok(mut anchors) = self.anchors.lock()
            && anchors.len() < MAX_ANCHORS
        {
            anchors.entry(ms).or_insert(offset);
        }
    }

    /// A packet boundary whose clock timestamp is at or before `target_ms`, as close to it as
    /// a few small reads find.
    fn place_before<R: Read + Seek>(&self, reader: &mut R, target_ms: u64) -> CaramelResult<u64> {
        let stride = self.layout.stride as u64;
        for _ in 0..MAX_GUESSES {
            let (lo, hi) = {
                let anchors = self
                    .anchors
                    .lock()
                    .map_err(|_| CaramelError::Internal("TS anchors poisoned".into()))?;
                let lo = anchors
                    .range(..=target_ms)
                    .next_back()
                    .map_or((0, 0), |(&ms, &off)| (ms, off));
                let hi = anchors.range(target_ms + 1..).next().map_or(
                    (self.duration_ms.max(target_ms + 1), self.file_size),
                    |(&ms, &off)| (ms, off),
                );
                (lo, hi)
            };
            if hi.1 <= lo.1 || hi.1 - lo.1 <= CLOSE_ENOUGH_BYTES {
                return Ok(lo.1);
            }
            let span_ms = u128::from(hi.0.saturating_sub(lo.0).max(1));
            let into_ms = u128::from(target_ms - lo.0);
            let guess =
                lo.1 + u64::try_from(u128::from(hi.1 - lo.1) * into_ms / span_ms).unwrap_or(0);
            // Never at either end: each guess must narrow the range.
            let guess = guess.clamp(
                lo.1 + stride,
                hi.1.saturating_sub(PROBE_BYTES).max(lo.1 + stride),
            );
            let guess = guess / stride * stride;
            let start = ts::resync(reader, self.layout, guess)?;
            match self.first_clock_time(reader, start)? {
                Some((ms, offset)) => {
                    if ms <= lo.0 && offset > lo.1 || ms >= hi.0 && offset < hi.1 {
                        // Timestamps out of order with the file (a clock that restarted):
                        // keep what is known.
                        return Ok(lo.1);
                    }
                    self.remember(ms, offset);
                }
                None => return Ok(lo.1),
            }
        }
        let anchors = self
            .anchors
            .lock()
            .map_err(|_| CaramelError::Internal("TS anchors poisoned".into()))?;
        Ok(anchors
            .range(..=target_ms)
            .next_back()
            .map_or(0, |(_, &off)| off))
    }

    /// The first PES start of the clock PID with a timestamp from `start`: its time and the
    /// offset of its packet.
    fn first_clock_time<R: Read + Seek>(
        &self,
        reader: &mut R,
        start: u64,
    ) -> CaramelResult<Option<(u64, u64)>> {
        let mut found = None;
        let mut offset = start;
        let stride = self.layout.stride as u64;
        read_packets(reader, self.layout, start, PROBE_BYTES, |packet| {
            if let Some(p) = ts::packet(packet)
                && p.unit_start
                && p.pid == self.clock_pid
                && let Some(header) = ts::pes(p.payload)
                && let Some(pts) = header.dts.or(header.pts)
                && let Some(ms) = self.ms_of(pts)
            {
                found = Some((ms, offset));
                return false;
            }
            offset += stride;
            true
        })?;
        Ok(found)
    }

    /// Frames of `track_numbers` for `[start_ms, end_ms)` (see the module documentation for
    /// where video starts and stops), in file order.
    pub fn read_frames<R: Read + Seek>(
        &self,
        reader: &mut R,
        start_ms: u64,
        end_ms: u64,
        track_numbers: &[u64],
    ) -> CaramelResult<Vec<MkvFrame>> {
        let mut states: HashMap<u16, StreamState> = HashMap::new();
        for (stream, track) in self.streams.iter().zip(&self.tracks) {
            if track_numbers.contains(&track.track_number) {
                states.insert(stream.pid, StreamState::new(stream, track));
            }
        }
        if states.is_empty() {
            return Ok(Vec::new());
        }
        let start_ns = start_ms.saturating_mul(1_000_000);
        let end_ns = end_ms.saturating_mul(1_000_000);
        // The window's video starts at its last key frame at or before `start_ms`: read from
        // further back when the first key frame read is already past it.
        for lead in LEADS_MS {
            let from = match lead {
                Some(lead) => self.place_before(reader, start_ms.saturating_sub(lead))?,
                None => 0,
            };
            let mut fresh = states.clone();
            if let Some(frames) =
                self.read_window(reader, from, start_ns, end_ns, &mut fresh, MAX_WINDOW_BYTES)?
            {
                return Ok(frames);
            }
            if from == 0 {
                break;
            }
        }
        Err(CaramelError::Validation(
            "no key frame found before the requested time".into(),
        ))
    }

    /// The units of a subtitle stream around `[start_ms, end_ms)`, with their times: from
    /// `SUBTITLE_LEAD_MS` before the window, to know what is on screen when it starts, to
    /// `SUBTITLE_TAIL_MS` after it, to know when its last line goes.
    ///
    /// Every packet of that part of the file is read: a transport stream has no index.
    pub fn read_subtitle<R: Read + Seek>(
        &self,
        reader: &mut R,
        subtitle: &TsSubtitle,
        start_ms: u64,
        end_ms: u64,
    ) -> CaramelResult<Vec<(u64, Vec<u8>)>> {
        let from = self.place_before(reader, start_ms.saturating_sub(SUBTITLE_LEAD_MS))?;
        let until = end_ms.saturating_add(SUBTITLE_TAIL_MS);
        let mut units: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut open: Option<(u64, Vec<u8>)> = None;
        let mut kept = 0_usize;
        let mut clock_ms = None;
        read_packets(
            reader,
            self.layout,
            from,
            MAX_SUBTITLE_WINDOW_BYTES,
            |packet| {
                let Some(p) = ts::packet(packet) else {
                    return true;
                };
                let header = if p.unit_start {
                    ts::pes(p.payload)
                } else {
                    None
                };
                if p.pid == self.clock_pid
                    && let Some(ms) = header
                        .as_ref()
                        .and_then(|h| h.dts.or(h.pts))
                        .and_then(|t| self.ms_of(t))
                {
                    clock_ms = Some(ms);
                    if ms >= until {
                        return false;
                    }
                }
                if p.pid != subtitle.pid {
                    return true;
                }
                if p.unit_start {
                    units.extend(open.take());
                    // Some channels send teletext without timestamps: it shows on arrival.
                    let ms = match header.as_ref().and_then(|h| h.pts) {
                        Some(pts) => self.ms_of(pts),
                        None => clock_ms,
                    };
                    if let (Some(header), Some(ms)) = (header, ms) {
                        let body = p.payload.get(header.payload_start..).unwrap_or_default();
                        open = Some((ms, body.to_vec()));
                    }
                } else if let Some((_, data)) = &mut open {
                    data.extend_from_slice(p.payload);
                }
                kept += p.payload.len();
                kept <= MAX_SUBTITLE_BYTES
            },
        )?;
        units.extend(open);
        Ok(units)
    }

    /// One attempt of [`Self::read_frames`] from `from`, reading at most `max_bytes`; `None`
    /// when the video's first key frame is already past the window's start (the reading must
    /// start earlier). An error when no key frame shows up until well past the window's end, or
    /// when `max_bytes` runs out before the window starts: what was read is then from another
    /// time, never the window.
    fn read_window<R: Read + Seek>(
        &self,
        reader: &mut R,
        from: u64,
        start_ns: u64,
        end_ns: u64,
        states: &mut HashMap<u16, StreamState>,
        max_bytes: u64,
    ) -> CaramelResult<Option<Vec<MkvFrame>>> {
        let mut out = Vec::new();
        let mut kept_bytes = 0_u64;
        let stride = self.layout.stride as u64;
        let mut offset = from;
        let mut video_done_at: Option<u64> = None;
        let mut failure: Option<CaramelError> = None;
        let mut no_key = false;
        read_packets(reader, self.layout, from, max_bytes, |packet| {
            let at = offset;
            offset += stride;
            let Some(p) = ts::packet(packet) else {
                return true;
            };
            let Some(state) = states.get_mut(&p.pid) else {
                return true;
            };
            if p.unit_start {
                let finished = state.take_unit();
                if let Some(unit) = finished
                    && let Err(err) =
                        self.emit(state, unit, start_ns, end_ns, &mut out, &mut kept_bytes)
                {
                    failure = Some(err);
                    return false;
                }
                if let Some(header) = ts::pes(p.payload) {
                    state.open_unit(header.pts, p.random_access);
                    if p.pid == self.clock_pid
                        && let Some(ms) = header.dts.or(header.pts).and_then(|t| self.ms_of(t))
                    {
                        self.remember(ms, at);
                    }
                    state.push(p.payload.get(header.payload_start..).unwrap_or_default());
                }
            } else {
                state.push(p.payload);
            }
            // Waiting for a key frame ends some time past the window: with one at or before
            // the start, the window has no picture of its own; with none at all, it has none.
            if p.pid == self.clock_pid || state.kind == TrackKind::Video {
                for video in states.values_mut().filter(|s| s.kind == TrackKind::Video) {
                    if !video.done && video.last_pts_ns > end_ns.saturating_add(KEY_WAIT_NS) {
                        if video.seen_key || video.started {
                            video.done = true;
                        } else {
                            no_key = true;
                            return false;
                        }
                    }
                }
            }
            // Stop once every track is past the window. The sound read alone has no video
            // to wait for, and no tail: it runs until its own tracks are done.
            let mut video = states.values().filter(|s| s.kind == TrackKind::Video);
            if video_done_at.is_none() && video.clone().next().is_some() && video.all(|s| s.done) {
                video_done_at = Some(at);
            }
            let audio_done = states
                .values()
                .filter(|s| s.kind != TrackKind::Video)
                .all(|s| s.done);
            match video_done_at {
                Some(done_at) => !audio_done && at - done_at < AUDIO_TAIL_BYTES,
                None => true,
            }
        })?;
        if let Some(err) = failure {
            return Err(err);
        }
        if no_key {
            return Err(CaramelError::Validation(
                "no key frame in the recording around the requested time".into(),
            ));
        }
        // `max_bytes` ran out before the end of the file: frames still waiting for the window
        // to start are from before it.
        let limit_reached = offset.saturating_sub(from).saturating_add(stride) > max_bytes
            && offset.saturating_add(stride) <= self.file_size;
        if limit_reached
            && states
                .values()
                .any(|s| s.kind == TrackKind::Video && !s.started && !s.done)
        {
            return Err(CaramelError::Validation(
                "the requested time is too far from where the reading could start".into(),
            ));
        }
        // The end of the file closes the last unit of each track.
        for state in states.values_mut() {
            if let Some(unit) = state.take_unit() {
                self.emit(state, unit, start_ns, end_ns, &mut out, &mut kept_bytes)?;
            }
            state.carry.clear();
        }
        for state in states.values_mut() {
            if state.kind != TrackKind::Video {
                continue;
            }
            if state.late && from > 0 {
                return Ok(None);
            }
            // Nothing past the window: the frames read so far are the end of the file.
            if !state.started {
                state.video.append(&mut state.pending);
            }
            let mut video = std::mem::take(&mut state.video);
            // Frames from the last key frame at or before the end belong to the next window,
            // unless this window runs past the end of the recording: then there is none. A
            // window that ends after the last picture but before the end of the recording
            // (longer sound) still has a next one, which starts at that last key frame.
            let past_end = video.iter().any(|f| f.pts_ns >= end_ns);
            let last_window = end_ns > self.duration_ms.saturating_mul(1_000_000);
            if state.done || past_end || !last_window {
                video.truncate(state.cut.unwrap_or(0));
            }
            out.extend(video);
        }
        Ok(Some(out))
    }

    /// Turns one complete elementary stream unit into frames of the window.
    fn emit(
        &self,
        state: &mut StreamState,
        unit: Unit,
        start_ns: u64,
        end_ns: u64,
        out: &mut Vec<MkvFrame>,
        kept_bytes: &mut u64,
    ) -> CaramelResult<()> {
        if state.kind == TrackKind::Video {
            if state.done {
                return Ok(());
            }
            let Some(pts) = unit.pts else {
                return Ok(());
            };
            let Some(pts_ns) = self.ns_of(pts) else {
                return Ok(());
            };
            state.last_pts_ns = state.last_pts_ns.max(pts_ns);
            let key = unit.random_access || is_key_unit(state.framing, &unit.data);
            if !state.started {
                if key && pts_ns <= start_ns {
                    // A later key frame at or before the start: the window begins here.
                    state.pending.clear();
                    state.seen_key = true;
                } else if key {
                    // The first key frame past the start: the window begins at the last one
                    // before it (or here, when the reading found none before it).
                    state.late = !state.seen_key;
                    state.started = true;
                    state.video.append(&mut state.pending);
                } else if !state.seen_key {
                    return Ok(());
                }
            }
            if state.started && key {
                if pts_ns > end_ns {
                    state.done = true;
                    return Ok(());
                }
                // The next window begins at the last key frame at or before its start, this
                // window's end: this one stops there.
                state.cut = Some(state.video.len());
            }
            let data = match state.framing {
                Framing::H264 | Framing::Hevc => length_prefixed(&unit.data, state.framing),
                _ => unit.data,
            };
            if data.is_empty() {
                return Ok(());
            }
            charge_window_frame(kept_bytes, data.len())?;
            let frame = MkvFrame {
                track_number: state.track_number,
                kind: TrackKind::Video,
                pts_ns,
                duration_ns: None,
                is_keyframe: key,
                data,
            };
            if state.started {
                state.video.push(frame);
            } else {
                state.pending.push(frame);
            }
            return Ok(());
        }
        state.audio_pts_ns = unit.pts.and_then(|pts| self.ns_of(pts));
        for frame in state.cut_audio(unit.data, start_ns, end_ns) {
            charge_window_frame(kept_bytes, frame.data.len())?;
            out.push(frame);
        }
        Ok(())
    }
}

/// The parts of a PES being put back together.
#[derive(Clone)]
struct Unit {
    pts: Option<u64>,
    random_access: bool,
    data: Vec<u8>,
}

/// What reading one track has reached.
#[derive(Clone)]
struct StreamState {
    track_number: u64,
    kind: TrackKind,
    framing: Framing,
    sample_rate: u32,
    /// LATM: the last configuration read.
    latm: Option<StreamMux>,
    unit: Option<Unit>,
    /// Video: the first key frame of the window was seen. Audio: unused.
    started: bool,
    /// Every frame of the window is read.
    done: bool,
    /// Audio bytes of a frame cut by the end of the previous PES.
    carry: Vec<u8>,
    /// Time of the PES being cut, in ns from the start of the file.
    audio_pts_ns: Option<u64>,
    /// Time of the next audio frame after the ones already cut.
    running_pts: Option<u64>,
    /// Video: a key frame at or before the window's start was read.
    seen_key: bool,
    /// Video: the first key frame read was already past the window's start.
    late: bool,
    /// Video frames from the last key frame at or before the start, until the window begins.
    pending: Vec<MkvFrame>,
    /// Video frames of the window.
    video: Vec<MkvFrame>,
    /// Where the window's video ends: at its last key frame at or before the window's end.
    cut: Option<usize>,
    /// Video: the latest time read, in ns from the start of the file.
    last_pts_ns: u64,
}

impl StreamState {
    fn new(stream: &TsTrack, track: &MkvTrack) -> Self {
        Self {
            track_number: track.track_number,
            kind: stream.kind,
            framing: stream.framing,
            sample_rate: track.sample_rate.unwrap_or(48_000).max(1),
            latm: stream.latm.clone(),
            unit: None,
            started: false,
            done: false,
            carry: Vec::new(),
            audio_pts_ns: None,
            running_pts: None,
            seen_key: false,
            late: false,
            pending: Vec::new(),
            video: Vec::new(),
            cut: None,
            last_pts_ns: 0,
        }
    }

    fn take_unit(&mut self) -> Option<Unit> {
        self.unit.take()
    }

    fn open_unit(&mut self, pts: Option<u64>, random_access: bool) {
        self.unit = Some(Unit {
            pts,
            random_access,
            data: Vec::new(),
        });
    }

    fn push(&mut self, bytes: &[u8]) {
        if let Some(unit) = &mut self.unit
            && unit.data.len() + bytes.len() <= MAX_PES_BYTES
        {
            unit.data.extend_from_slice(bytes);
        }
    }

    /// Cuts the audio frames out of one PES payload. The first frame that starts in it takes
    /// the PES timestamp (already in `audio_pts_ns`); a frame begun in the previous PES keeps
    /// the time that followed the previous frames.
    fn cut_audio(&mut self, data: Vec<u8>, start_ns: u64, end_ns: u64) -> Vec<MkvFrame> {
        let pes_pts = self.audio_pts_ns;
        let mut carried = std::mem::take(&mut self.carry);
        if self.framing == Framing::BlurayLpcm {
            // LPCM has no sync word: only the start of a PES is known to be a header.
            carried.clear();
        }
        let carried_len = carried.len();
        let mut buf = carried;
        buf.extend_from_slice(&data);
        let mut frames = Vec::new();
        let mut at = 0;
        let mut running = self.running_pts;
        let mut pes_pts_used = carried_len == 0;
        if pes_pts_used {
            running = pes_pts.or(running);
        }
        while at < buf.len() {
            if !pes_pts_used && at >= carried_len {
                running = pes_pts.or(running);
                pes_pts_used = true;
            }
            let Some(found) = next_audio_frame(self.framing, &buf[at..]) else {
                break;
            };
            match found {
                AudioFrame::Skip(n) => {
                    at += n;
                }
                AudioFrame::NeedMore => break,
                AudioFrame::Frame {
                    skip,
                    header,
                    len,
                    samples,
                } => {
                    // A frame never runs past what was read (`next_audio_frame` asks for more
                    // first); stop rather than panic if one ever did.
                    let Some(body) = buf.get(at + skip + header..at + skip + len) else {
                        break;
                    };
                    if !pes_pts_used && at + skip >= carried_len {
                        running = pes_pts.or(running);
                        pes_pts_used = true;
                    }
                    let duration =
                        u64::from(samples) * 1_000_000_000 / u64::from(self.sample_rate.max(1));
                    // `data` is only called, and the frame only copied, inside the window.
                    let mut keep = |data: &mut dyn FnMut() -> Vec<u8>| {
                        let Some(pts) = running else { return };
                        running = Some(pts.saturating_add(duration));
                        if pts >= end_ns {
                            self.done = true;
                        } else if pts >= start_ns {
                            let data = data();
                            if !data.is_empty() {
                                frames.push(MkvFrame {
                                    track_number: self.track_number,
                                    kind: TrackKind::Audio,
                                    pts_ns: pts,
                                    duration_ns: Some(duration),
                                    is_keyframe: true,
                                    data,
                                });
                            }
                        }
                    };
                    match self.framing {
                        // Always read: a frame before the window may hold the settings of
                        // the ones in it. A damaged one still takes its time.
                        Framing::Latm => {
                            let units = latm::access_units(body, &mut self.latm);
                            for mut unit in units.unwrap_or_else(|| vec![Vec::new()]) {
                                keep(&mut || std::mem::take(&mut unit));
                            }
                        }
                        Framing::BlurayLpcm => keep(&mut || {
                            lpcm_frame(body).map_or_else(Vec::new, |f| {
                                f.reorder(body.get(LPCM_HEADER..).unwrap_or_default())
                            })
                        }),
                        _ => keep(&mut || body.to_vec()),
                    }
                    at += skip + len;
                }
            }
        }
        if !pes_pts_used {
            running = pes_pts.or(running);
        }
        self.running_pts = running;
        // What is left is the start of a frame that ends in the next PES (or junk, which the
        // next call skips).
        if at < buf.len() {
            self.carry = buf[at..].to_vec();
            if self.carry.len() > MAX_PES_BYTES {
                self.carry.clear();
            }
        }
        frames
    }
}

/// The framing and the track description of a probed stream; `None` for one this reader
/// cannot play.
fn track_of(codec: &str, head: &[u8]) -> Option<(Framing, MkvTrack)> {
    let base = MkvTrack {
        track_number: 0,
        kind: TrackKind::Video,
        codec: MkvCodec::Other(String::new()),
        codec_id: String::new(),
        codec_private: Vec::new(),
        default_duration_ns: None,
        is_default: false,
        language: None,
        name: None,
        width: None,
        height: None,
        sample_rate: None,
        channels: None,
        bit_depth: None,
        header_strip_bytes: Vec::new(),
        zlib_compressed: false,
        dv_config: None,
        codec_delay_ns: 0,
        quarter_turns: 0,
    };
    let video = |codec: MkvCodec, codec_id: &str, private: Vec<u8>, params: VideoParams| MkvTrack {
        codec,
        codec_id: codec_id.to_owned(),
        codec_private: private,
        width: Some(params.width),
        height: Some(params.height),
        ..base.clone()
    };
    match codec {
        "h264" => {
            let params = video_params(codec, head)?;
            let private = avcc_record(head, params)?;
            Some((
                Framing::H264,
                video(MkvCodec::H264, "V_MPEG4/ISO/AVC", private, params),
            ))
        }
        "hevc" => {
            let params = video_params(codec, head)?;
            let private = hvcc_record(head, params)?;
            Some((
                Framing::Hevc,
                video(MkvCodec::Hevc, "V_MPEGH/ISO/HEVC", private, params),
            ))
        }
        "mpeg2video" => {
            let params = video_params(codec, head)?;
            let private = mpeg2_sequence_header(head)?;
            Some((
                Framing::Mpeg2,
                video(MkvCodec::Mpeg2, "V_MPEG2", private, params),
            ))
        }
        "aac" => {
            let at = (0..head.len()).find(|&i| adts_frame(&head[i..]).is_some())?;
            let h = &head[at..];
            let profile = h[2] >> 6;
            let rate_index = (h[2] >> 2) & 0x0F;
            let channel_config = ((h[2] & 1) << 2) | (h[3] >> 6);
            let sample_rate = *ADTS_RATES.get(usize::from(rate_index))?;
            let asc = u16::from(profile + 1) << 11
                | u16::from(rate_index) << 7
                | u16::from(channel_config) << 3;
            Some((
                Framing::Adts,
                MkvTrack {
                    kind: TrackKind::Audio,
                    codec: MkvCodec::Aac,
                    codec_id: "A_AAC".into(),
                    codec_private: asc.to_be_bytes().to_vec(),
                    sample_rate: Some(sample_rate),
                    channels: Some(match channel_config {
                        7 => 8,
                        n => u16::from(n),
                    }),
                    ..base
                },
            ))
        }
        "ac3" | "eac3" | "truehd" => {
            let at = head.windows(2).position(|w| w == [0x0B, 0x77])?;
            let (_, _, sample_rate, eac3) = ac3_frame(&head[at..])?;
            let (mkv_codec, codec_id) = if eac3 {
                (MkvCodec::Eac3, "A_EAC3")
            } else {
                (MkvCodec::Ac3, "A_AC3")
            };
            let framing = if codec == "truehd" {
                Framing::Ac3InTrueHd
            } else {
                Framing::Ac3
            };
            Some((
                framing,
                MkvTrack {
                    kind: TrackKind::Audio,
                    codec: mkv_codec,
                    codec_id: codec_id.into(),
                    sample_rate: Some(sample_rate),
                    ..base
                },
            ))
        }
        "aac_latm" => {
            let mux = latm::first_mux(head)?;
            Some((
                Framing::Latm,
                MkvTrack {
                    kind: TrackKind::Audio,
                    codec: MkvCodec::Aac,
                    codec_id: "A_AAC".into(),
                    codec_private: mux.config,
                    sample_rate: Some(mux.sample_rate),
                    channels: Some(mux.channels),
                    ..base
                },
            ))
        }
        "pcm_bluray" => {
            let frame = lpcm_frame(head)?;
            Some((
                Framing::BlurayLpcm,
                MkvTrack {
                    kind: TrackKind::Audio,
                    codec: MkvCodec::PcmIntBe,
                    codec_id: "A_PCM/INT/BIG".into(),
                    sample_rate: Some(frame.sample_rate),
                    channels: u16::try_from(frame.order.len()).ok(),
                    bit_depth: u16::try_from(frame.width * 8).ok(),
                    ..base
                },
            ))
        }
        "mp1" | "mp2" | "mp3" => {
            let (layer, mkv_codec, codec_id) = match codec {
                "mp1" => (1, MkvCodec::Mp1, "A_MPEG/L1"),
                "mp2" => (2, MkvCodec::Mp2, "A_MPEG/L2"),
                _ => (3, MkvCodec::Mp3, "A_MPEG/L3"),
            };
            let frame = (0..head.len()).find_map(|i| mpeg_audio_frame(&head[i..], layer))?;
            Some((
                Framing::MpegAudio(layer),
                MkvTrack {
                    kind: TrackKind::Audio,
                    codec: mkv_codec,
                    codec_id: codec_id.into(),
                    sample_rate: Some(frame.sample_rate),
                    channels: Some(frame.channels),
                    ..base
                },
            ))
        }
        "dts" => {
            let at = head.windows(4).position(|w| w == DTS_SYNC)?;
            let header = dts::parse_core_header(&head[at..])?;
            Some((
                Framing::Dts,
                MkvTrack {
                    kind: TrackKind::Audio,
                    codec: MkvCodec::Dts,
                    codec_id: "A_DTS".into(),
                    sample_rate: Some(header.sample_rate),
                    channels: Some(header.channels),
                    ..base
                },
            ))
        }
        _ => None,
    }
}

const DTS_SYNC: [u8; 4] = [0x7F, 0xFE, 0x80, 0x01];
/// DTS-HD extension substream sync word.
const DTS_EXSS_SYNC: [u8; 4] = [0x64, 0x58, 0x20, 0x25];
/// AAC sample rates by ADTS `sampling_frequency_index`.
const ADTS_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];
/// AC-3 bit rates in kbit/s by `frmsizecod >> 1`.
const AC3_KBPS: [u32; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];
const AC3_RATES: [u32; 3] = [48_000, 44_100, 32_000];
/// MPEG-1 Layer I bit rates in kbit/s by `bitrate_index` (0 = free format, not supported).
const MPEG1_L1_KBPS: [u32; 15] = [
    0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
];
/// MPEG-1 Layer II bit rates.
const MPEG1_L2_KBPS: [u32; 15] = [
    0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
];
/// MPEG-1 Layer III bit rates.
const MPEG1_L3_KBPS: [u32; 15] = [
    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
/// MPEG-2 / 2.5 (low sampling frequencies) Layer I bit rates.
const LSF_L1_KBPS: [u32; 15] = [
    0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
];
/// MPEG-2 / 2.5 Layer II and III bit rates.
const LSF_L2_L3_KBPS: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
/// MPEG-1 sample rates by `sampling_frequency`; MPEG-2 halves them, MPEG-2.5 quarters them.
const MPEG1_RATES: [u32; 3] = [44_100, 48_000, 32_000];

/// One MPEG audio frame header.
struct MpegAudioFrame {
    len: usize,
    samples: u32,
    sample_rate: u32,
    channels: u16,
}

/// The MPEG audio frame of `layer` (1, 2 or 3) starting at `buf[0]` (ISO/IEC 11172-3
/// § 2.4.2.3); `None` for another layer, free format or a reserved field.
fn mpeg_audio_frame(buf: &[u8], layer: u8) -> Option<MpegAudioFrame> {
    let h = buf.get(..4)?;
    if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (h[1] >> 3) & 0x03; // 3: MPEG-1, 2: MPEG-2, 0: MPEG-2.5, 1: reserved
    if version == 1 || 4 - ((h[1] >> 1) & 0x03) != layer {
        return None;
    }
    let mpeg1 = version == 3;
    let kbps_table = match (mpeg1, layer) {
        (true, 1) => &MPEG1_L1_KBPS,
        (true, 2) => &MPEG1_L2_KBPS,
        (true, _) => &MPEG1_L3_KBPS,
        (false, 1) => &LSF_L1_KBPS,
        (false, _) => &LSF_L2_L3_KBPS,
    };
    let kbps = *kbps_table.get(usize::from(h[2] >> 4))?;
    let base_rate = MPEG1_RATES.get(usize::from((h[2] >> 2) & 0x03))?;
    let sample_rate = match version {
        3 => *base_rate,
        2 => base_rate / 2,
        _ => base_rate / 4,
    };
    if kbps == 0 {
        return None;
    }
    let padding = u32::from((h[2] >> 1) & 0x01);
    let samples = match layer {
        1 => 384,
        3 if !mpeg1 => 576,
        _ => 1152,
    };
    // Layer I counts in 4-byte slots, the others in bytes.
    let slot = if layer == 1 { 4 } else { 1 };
    let len = (samples / 8 / slot * kbps * 1000 / sample_rate + padding) * slot;
    Some(MpegAudioFrame {
        len: usize::try_from(len).ok()?,
        samples,
        sample_rate,
        channels: if h[3] >> 6 == 3 { 1 } else { 2 },
    })
}

/// Bytes before the samples of a Blu-ray LPCM frame.
const LPCM_HEADER: usize = 4;

/// The header of a Blu-ray LPCM frame, which starts each PES of the track.
struct LpcmFrame {
    /// Whole length, header included.
    len: usize,
    sample_rate: u32,
    /// Bytes per sample (2, or 3 for 20 and 24 bits).
    width: usize,
    /// Channels stored: an odd number of them is followed by a silent one.
    stored: usize,
    /// Where each output channel comes from.
    order: &'static [LpcmSource],
}

/// Where one output channel (WAV order) of a Blu-ray LPCM track comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LpcmSource {
    Stored(usize),
    /// The single surround of a layout, at -3 dB in each of the two output surrounds.
    Shared(usize),
    Silent,
}

/// The output channels of a `channel_assignment`, in WAV order. Layouts the conversion does
/// not know (one surround, 7.0) are placed in the next larger one it does.
fn lpcm_order(assignment: u8) -> Option<(usize, &'static [LpcmSource])> {
    use LpcmSource::{Shared, Silent, Stored as S};
    Some(match assignment {
        1 => (1, &[S(0)]),
        3 => (2, &[S(0), S(1)]),
        4 => (3, &[S(0), S(1), S(2)]),
        // L R S
        5 => (3, &[S(0), S(1), Shared(2), Shared(2)]),
        // L R C S
        6 => (4, &[S(0), S(1), S(2), Shared(3), Shared(3)]),
        // L R Ls Rs
        7 => (4, &[S(0), S(1), S(2), S(3)]),
        8 => (5, &[S(0), S(1), S(2), S(3), S(4)]),
        // L R C Ls Rs LFE
        9 => (6, &[S(0), S(1), S(2), S(5), S(3), S(4)]),
        // L R C Ls Lb Rb Rs
        10 => (7, &[S(0), S(1), S(2), Silent, S(4), S(5), S(3), S(6)]),
        // L R C Ls Lb Rb Rs LFE
        11 => (8, &[S(0), S(1), S(2), S(7), S(4), S(5), S(3), S(6)]),
        _ => return None,
    })
}

fn lpcm_frame(buf: &[u8]) -> Option<LpcmFrame> {
    let h = buf.get(..LPCM_HEADER)?;
    let (channels, order) = lpcm_order(h[2] >> 4)?;
    let sample_rate = match h[2] & 0x0F {
        1 => 48_000,
        4 => 96_000,
        5 => 192_000,
        _ => return None,
    };
    let width = match h[3] >> 6 {
        1 => 2,
        2 | 3 => 3,
        _ => return None,
    };
    Some(LpcmFrame {
        len: usize::from(u16::from_be_bytes([h[0], h[1]])) + LPCM_HEADER,
        sample_rate,
        width,
        stored: channels.next_multiple_of(2),
        order,
    })
}

impl LpcmFrame {
    fn samples(&self) -> usize {
        (self.len - LPCM_HEADER) / (self.stored * self.width)
    }

    /// The samples in WAV channel order, still big-endian.
    fn reorder(&self, samples: &[u8]) -> Vec<u8> {
        let row_len = self.stored * self.width;
        let mut out = Vec::with_capacity(samples.len() / row_len * self.order.len() * self.width);
        for row in samples.chunks_exact(row_len) {
            for source in self.order {
                match *source {
                    LpcmSource::Stored(i) => {
                        out.extend_from_slice(&row[i * self.width..(i + 1) * self.width]);
                    }
                    LpcmSource::Shared(i) => {
                        let bytes = &row[i * self.width..(i + 1) * self.width];
                        // Left-aligned in 32 bits, so both widths share the arithmetic.
                        let mut wide = [0_u8; 4];
                        wide[..self.width].copy_from_slice(bytes);
                        let half_power =
                            f64::from(i32::from_be_bytes(wide)) * std::f64::consts::FRAC_1_SQRT_2;
                        #[expect(
                            clippy::cast_possible_truncation,
                            reason = "smaller than the i32 it comes from"
                        )]
                        let bytes = (half_power as i32).to_be_bytes();
                        out.extend_from_slice(&bytes[..self.width]);
                    }
                    LpcmSource::Silent => out.extend(std::iter::repeat_n(0, self.width)),
                }
            }
        }
        out
    }
}

/// An ADTS frame at the start of `data`: header length, frame length.
fn adts_frame(data: &[u8]) -> Option<(usize, usize)> {
    if data.len() < 7 || data[0] != 0xFF || data[1] & 0xF6 != 0xF0 {
        return None;
    }
    if usize::from((data[2] >> 2) & 0x0F) >= ADTS_RATES.len() {
        return None;
    }
    let header = if data[1] & 0x01 == 0 { 9 } else { 7 };
    let len =
        usize::from(data[3] & 0x03) << 11 | usize::from(data[4]) << 3 | usize::from(data[5] >> 5);
    (len > header).then_some((header, len))
}

/// An AC-3 or E-AC-3 syncframe at the start of `data`: length, samples per channel, sample
/// rate, E-AC-3.
fn ac3_frame(data: &[u8]) -> Option<(usize, u32, u32, bool)> {
    if data.len() < 6 || data[0] != 0x0B || data[1] != 0x77 {
        return None;
    }
    let bsid = data[5] >> 3;
    if bsid > 10 {
        // E-AC-3: frmsiz is the frame length in 16-bit words, minus one.
        let words = (usize::from(data[2] & 0x07) << 8 | usize::from(data[3])) + 1;
        let fscod = data[4] >> 6;
        let (rate, samples) = if fscod == 3 {
            let fscod2 = (data[4] >> 4) & 0x03;
            (*[24_000, 22_050, 16_000].get(usize::from(fscod2))?, 6 * 256)
        } else {
            let blocks = [1, 2, 3, 6][usize::from((data[4] >> 4) & 0x03)];
            (AC3_RATES[usize::from(fscod)], blocks * 256)
        };
        return Some((words * 2, samples, rate, true));
    }
    let fscod = usize::from(data[4] >> 6);
    let code = usize::from(data[4] & 0x3F);
    let kbps = *AC3_KBPS.get(code >> 1)?;
    let rate = *AC3_RATES.get(fscod)?;
    let words = match rate {
        48_000 => kbps * 2,
        32_000 => kbps * 3,
        _ => kbps * 1536 * 1000 / (16 * 44_100) + u32::from(code & 1 == 1),
    };
    Some((usize::try_from(words).ok()? * 2, 1536, rate, false))
}

/// What the start of an audio buffer holds.
enum AudioFrame {
    /// Bytes that start no frame (junk, TrueHD units of a Blu-ray stream): skip them.
    Skip(usize),
    /// A frame starts here but its end is not in the buffer yet.
    NeedMore,
    /// A frame after `skip` bytes: its header length (removed), whole length, samples.
    Frame {
        skip: usize,
        header: usize,
        len: usize,
        samples: u32,
    },
}

fn next_audio_frame(framing: Framing, buf: &[u8]) -> Option<AudioFrame> {
    match framing {
        Framing::Adts => {
            let Some(at) = (0..buf.len())
                .find(|&i| buf[i] == 0xFF && buf.get(i + 1).is_some_and(|b| b & 0xF6 == 0xF0))
            else {
                return Some(AudioFrame::Skip(buf.len().saturating_sub(1).max(1)));
            };
            if at > 0 {
                return Some(AudioFrame::Skip(at));
            }
            if buf.len() < 9 {
                return Some(AudioFrame::NeedMore);
            }
            let Some((header, len)) = adts_frame(buf) else {
                return Some(AudioFrame::Skip(1));
            };
            if buf.len() < len {
                return Some(AudioFrame::NeedMore);
            }
            Some(AudioFrame::Frame {
                skip: 0,
                header,
                len,
                samples: 1024,
            })
        }
        Framing::Latm => {
            let Some(at) = buf
                .windows(2)
                .position(|w| w[0] == 0x56 && w[1] & 0xE0 == 0xE0)
            else {
                return Some(AudioFrame::Skip(buf.len().saturating_sub(1).max(1)));
            };
            if at > 0 {
                return Some(AudioFrame::Skip(at));
            }
            let Some(len) = latm::loas_len(buf) else {
                return Some(AudioFrame::NeedMore);
            };
            if buf.len() < len {
                return Some(AudioFrame::NeedMore);
            }
            // Unpacked by `latm::access_units`, one duration each.
            Some(AudioFrame::Frame {
                skip: 0,
                header: 0,
                len,
                samples: 1024,
            })
        }
        Framing::BlurayLpcm => {
            // Without a whole frame here, the rest of the PES says nothing.
            let Some(frame) = lpcm_frame(buf).filter(|f| f.len <= buf.len()) else {
                return Some(AudioFrame::Skip(buf.len()));
            };
            Some(AudioFrame::Frame {
                skip: 0,
                header: 0,
                len: frame.len,
                samples: u32::try_from(frame.samples()).ok()?,
            })
        }
        Framing::MpegAudio(layer) => {
            if buf.len() < 4 {
                return Some(AudioFrame::NeedMore);
            }
            let Some(at) = (0..buf.len()).find(|&i| mpeg_audio_frame(&buf[i..], layer).is_some())
            else {
                return Some(AudioFrame::Skip(buf.len().saturating_sub(3).max(1)));
            };
            if at > 0 {
                return Some(AudioFrame::Skip(at));
            }
            let Some(frame) = mpeg_audio_frame(buf, layer) else {
                return Some(AudioFrame::NeedMore);
            };
            if buf.len() < frame.len {
                return Some(AudioFrame::NeedMore);
            }
            // The decoder reads the header itself: it stays in the frame.
            Some(AudioFrame::Frame {
                skip: 0,
                header: 0,
                len: frame.len,
                samples: frame.samples,
            })
        }
        Framing::Ac3 | Framing::Ac3InTrueHd => {
            if framing == Framing::Ac3InTrueHd && buf.len() >= 2 && buf[..2] != [0x0B, 0x77] {
                // A TrueHD access unit: its length (in 16-bit words) is in its first bytes.
                if buf.len() < 4 {
                    return Some(AudioFrame::NeedMore);
                }
                let len = (usize::from(buf[0] & 0x0F) << 8 | usize::from(buf[1])) * 2;
                return Some(if len >= 4 && len <= buf.len() {
                    AudioFrame::Skip(len)
                } else if len >= 4 {
                    AudioFrame::NeedMore
                } else {
                    AudioFrame::Skip(1)
                });
            }
            let Some(at) = buf.windows(2).position(|w| w == [0x0B, 0x77]) else {
                return Some(AudioFrame::Skip(buf.len().saturating_sub(1).max(1)));
            };
            if at > 0 {
                return Some(AudioFrame::Skip(at));
            }
            if buf.len() < 6 {
                return Some(AudioFrame::NeedMore);
            }
            let Some((mut len, samples, _, eac3)) = ac3_frame(buf) else {
                return Some(AudioFrame::Skip(1));
            };
            if buf.len() < len {
                return Some(AudioFrame::NeedMore);
            }
            // E-AC-3 dependent substreams (7.1) belong to the same access unit.
            if eac3 {
                loop {
                    let rest = &buf[len..];
                    if rest.len() < 6 {
                        if rest.is_empty() {
                            break;
                        }
                        return Some(AudioFrame::NeedMore);
                    }
                    match ac3_frame(rest) {
                        Some((dep_len, _, _, true)) if (rest[2] >> 6) == 1 => {
                            if rest.len() < dep_len {
                                return Some(AudioFrame::NeedMore);
                            }
                            len += dep_len;
                        }
                        _ => break,
                    }
                }
            }
            Some(AudioFrame::Frame {
                skip: 0,
                header: 0,
                len,
                samples,
            })
        }
        Framing::Dts => {
            let Some(at) = buf.windows(4).position(|w| w == DTS_SYNC) else {
                return Some(AudioFrame::Skip(buf.len().saturating_sub(3).max(1)));
            };
            if at > 0 {
                return Some(AudioFrame::Skip(at));
            }
            if buf.len() < 16 {
                return Some(AudioFrame::NeedMore);
            }
            let Some(header) = dts::parse_core_header(buf) else {
                return Some(AudioFrame::Skip(1));
            };
            let mut len = header.frame_size;
            if buf.len() < len {
                return Some(AudioFrame::NeedMore);
            }
            // A DTS-HD extension substream follows the core in the same access unit: it ends
            // where the next core frame starts.
            if buf.get(len..len + 4) == Some(&DTS_EXSS_SYNC[..]) {
                match buf[len..].windows(4).position(|w| w == DTS_SYNC) {
                    Some(next) => len += next,
                    None => return Some(AudioFrame::NeedMore),
                }
            }
            Some(AudioFrame::Frame {
                skip: 0,
                header: 0,
                len,
                samples: header.samples_per_frame,
            })
        }
        Framing::H264 | Framing::Hevc | Framing::Mpeg2 => None,
    }
}

/// Whether one picture (a whole PES of a video stream) is a place to start decoding: an IDR
/// or IRAP picture, or one that carries a sequence header (broadcasters send a sequence
/// header with each I picture of an open GOP).
fn is_key_unit(framing: Framing, data: &[u8]) -> bool {
    match framing {
        Framing::H264 => {
            annex_b(data).any(|nal| nal.first().is_some_and(|h| matches!(h & 0x1F, 5 | 7)))
        }
        Framing::Hevc => annex_b(data).any(|nal| {
            nal.first()
                .is_some_and(|h| matches!((h >> 1) & 0x3F, 16..=21 | 32 | 33))
        }),
        Framing::Mpeg2 => data.windows(4).any(|w| w == [0, 0, 1, 0xB3]),
        _ => true,
    }
}

/// The NAL units of an Annex B stream, without start codes.
fn annex_b(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let start_code_after = |from: usize| {
        data.get(from..)
            .and_then(|rest| rest.windows(3).position(|w| w == [0, 0, 1]))
            .map(|at| from + at)
    };
    let mut next = start_code_after(0).map(|at| at + 3);
    std::iter::from_fn(move || {
        let start = next?;
        let code = start_code_after(start);
        next = code.map(|at| at + 3);
        let mut end = code.unwrap_or(data.len());
        while end > start && data[end - 1] == 0 {
            end -= 1;
        }
        Some(&data[start..end])
    })
}

/// An Annex B picture as fMP4 wants it: each NAL unit after its length on 4 bytes, without
/// the access unit delimiters and filler data.
fn length_prefixed(data: &[u8], framing: Framing) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    for nal in annex_b(data) {
        let Some(&first) = nal.first() else {
            continue;
        };
        let skip = match framing {
            Framing::H264 => matches!(first & 0x1F, 9 | 12),
            Framing::Hevc => matches!((first >> 1) & 0x3F, 35 | 38),
            _ => false,
        };
        if skip {
            continue;
        }
        let Ok(len) = u32::try_from(nal.len()) else {
            continue;
        };
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(nal);
    }
    out
}

/// The first NAL unit of `nal_type` (H.264 `nal_unit_type`).
fn h264_nal(data: &[u8], nal_type: u8) -> Option<&[u8]> {
    annex_b(data).find(|nal| nal.first().is_some_and(|h| h & 0x1F == nal_type))
}

fn hevc_nal(data: &[u8], nal_type: u8) -> Option<&[u8]> {
    annex_b(data).find(|nal| nal.len() > 2 && (nal[0] >> 1) & 0x3F == nal_type)
}

/// `avcC` (ISO/IEC 14496-15 § 5.3.3.1) from the first SPS and PPS, with 4-byte NAL lengths.
fn avcc_record(head: &[u8], params: VideoParams) -> Option<Vec<u8>> {
    let sps = h264_nal(head, 7).filter(|s| s.len() >= 4)?;
    let pps = h264_nal(head, 8)?;
    let mut out = vec![1, sps[1], sps[2], sps[3], 0xFF, 0xE1];
    out.extend_from_slice(&u16::try_from(sps.len()).ok()?.to_be_bytes());
    out.extend_from_slice(sps);
    out.push(1);
    out.extend_from_slice(&u16::try_from(pps.len()).ok()?.to_be_bytes());
    out.extend_from_slice(pps);
    if matches!(sps[1], 100 | 110 | 122 | 144) {
        out.extend_from_slice(&[
            0xFC | (params.chroma_format_idc & 0x03) as u8,
            0xF8 | (params.bit_depth_luma.saturating_sub(8) & 0x07) as u8,
            0xF8 | (params.bit_depth_chroma.saturating_sub(8) & 0x07) as u8,
            0,
        ]);
    }
    Some(out)
}

/// Removes the emulation prevention bytes (`00 00 03`).
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0_u8;
    for &byte in data {
        if zeros >= 2 && byte == 0x03 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 {
            zeros.saturating_add(1)
        } else {
            0
        };
        out.push(byte);
    }
    out
}

/// `hvcC` (ISO/IEC 14496-15 § 8.3.3.1) from the first VPS, SPS and PPS, with 4-byte NAL
/// lengths. The profile, tier and level are copied from the SPS.
fn hvcc_record(head: &[u8], params: VideoParams) -> Option<Vec<u8>> {
    let vps = hevc_nal(head, 32)?;
    let sps = hevc_nal(head, 33)?;
    let pps = hevc_nal(head, 34)?;
    // general_profile_tier_level: 12 bytes after the NAL header (2) and one byte of ids.
    let rbsp = unescape(sps.get(2..)?.get(..16.min(sps.len() - 2))?);
    let ptl = rbsp.get(1..13)?;
    let temporal_nesting = rbsp[0] & 0x01;
    let max_sub_layers = (rbsp[0] >> 1) & 0x07;
    let mut out = Vec::with_capacity(23 + vps.len() + sps.len() + pps.len() + 15);
    out.push(1);
    out.extend_from_slice(ptl);
    out.extend_from_slice(&[0xF0, 0x00]); // min_spatial_segmentation_idc = 0
    out.push(0xFC); // parallelismType = 0
    out.push(0xFC | (params.chroma_format_idc & 0x03) as u8);
    out.push(0xF8 | (params.bit_depth_luma.saturating_sub(8) & 0x07) as u8);
    out.push(0xF8 | (params.bit_depth_chroma.saturating_sub(8) & 0x07) as u8);
    out.extend_from_slice(&[0, 0]); // avgFrameRate
    // constantFrameRate 0, numTemporalLayers, temporalIdNested, lengthSizeMinusOne 3.
    out.push(((max_sub_layers + 1) & 0x07) << 3 | temporal_nesting << 2 | 0x03);
    out.push(3);
    for (nal_type, nal) in [(32_u8, vps), (33, sps), (34, pps)] {
        out.push(0x80 | nal_type);
        out.extend_from_slice(&1_u16.to_be_bytes());
        out.extend_from_slice(&u16::try_from(nal.len()).ok()?.to_be_bytes());
        out.extend_from_slice(nal);
    }
    Some(out)
}

/// The MPEG-2 sequence header and its extensions, up to the first GOP or picture.
fn mpeg2_sequence_header(head: &[u8]) -> Option<Vec<u8>> {
    let at = head.windows(4).position(|w| w == [0, 0, 1, 0xB3])?;
    let rest = &head[at + 4..];
    let end = rest
        .windows(4)
        .position(|w| w[..3] == [0, 0, 1] && matches!(w[3], 0x00 | 0xB8))
        .map_or(head.len(), |p| at + 4 + p);
    Some(head[at..end].to_vec())
}

/// Reads packets from `start` until `limit` bytes are read, the end of the file, or `on_packet`
/// returns `false`. Each packet is handed from its sync byte.
fn read_packets<R: Read + Seek>(
    reader: &mut R,
    layout: Layout,
    start: u64,
    limit: u64,
    mut on_packet: impl FnMut(&[u8]) -> bool,
) -> CaramelResult<()> {
    reader.seek(SeekFrom::Start(start))?;
    let mut read = 0_u64;
    let mut chunk = vec![0_u8; layout.stride * CHUNK_PACKETS];
    while read < limit {
        let room = usize::try_from(limit - read).unwrap_or(usize::MAX);
        let want = chunk.len().min(room / layout.stride * layout.stride);
        if want == 0 {
            break;
        }
        let filled = ts::read_full(reader, &mut chunk[..want])?;
        if filled < layout.stride {
            break;
        }
        read += filled as u64;
        for packet in chunk[..filled].chunks_exact(layout.stride) {
            if !on_packet(&packet[layout.prefix..]) {
                return Ok(());
            }
        }
        if filled < want {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::process::Command;

    /// 40 s of H.264 at about 3 Mbit/s (key frame every 2 s) and AAC: big enough for the
    /// guesses to run with the test sizes above.
    fn recording(dir: &Path) -> std::path::PathBuf {
        recording_at(dir, "3M")
    }

    fn recording_at(dir: &Path, bitrate: &str) -> std::path::PathBuf {
        let out = dir.join(format!("long-{bitrate}.ts"));
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=25:duration=40",
            ])
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=40",
            ])
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-b:v",
                bitrate,
                "-g",
                "50",
            ])
            .args(["-c:a", "aac", "-f", "mpegts"])
            .arg(&out)
            .status()
            .expect("ffmpeg must be installed for tests");
        assert!(status.success());
        out
    }

    fn key(frame: &MkvFrame) -> (u64, u64, bool, usize) {
        (
            frame.track_number,
            frame.pts_ns,
            frame.is_keyframe,
            frame.data.len(),
        )
    }

    #[test]
    fn a_window_found_by_guessing_holds_the_frames_a_full_read_finds() {
        let dir = tempfile::tempdir().unwrap();
        let path = recording(dir.path());
        let index = TsIndex::open(&path).unwrap();
        assert!(index.file_size > 8 * 1024 * 1024, "{}", index.file_size);
        let tracks: Vec<u64> = index.tracks.iter().map(|t| t.track_number).collect();
        let mut file = File::open(&path).unwrap();
        let all = index.read_frames(&mut file, 0, u64::MAX, &tracks).unwrap();

        for (start, end) in [
            (24_000, 28_000),
            (8_000, 12_000),
            (36_000, 40_000),
            (16_000, 20_000),
        ] {
            let fresh = TsIndex::open(&path).unwrap();
            let window = fresh.read_frames(&mut file, start, end, &tracks).unwrap();
            // Guesses were made: places other than the start of the file are known.
            assert!(fresh.anchors.lock().unwrap().len() > 2);
            // The video runs from the last key frame at or before the start to the last key
            // frame at or before the end, so that windows side by side join exactly.
            let last_key_at = |ms: u64| {
                all.iter()
                    .filter(|f| {
                        f.kind == TrackKind::Video && f.is_keyframe && f.pts_ns <= ms * 1_000_000
                    })
                    .map(|f| f.pts_ns)
                    .next_back()
            };
            let video_start = last_key_at(start).unwrap();
            // Only a window past the end of the recording keeps the frames after its last
            // key frame: the recording's sound can end after its last picture.
            let video_end = if end > fresh.duration_ms {
                u64::MAX
            } else {
                last_key_at(end).unwrap()
            };
            let mut expected: Vec<_> = all
                .iter()
                .filter(|f| match f.kind {
                    TrackKind::Video => {
                        let at = all.iter().position(|g| std::ptr::eq(g, *f)).unwrap();
                        let first = all
                            .iter()
                            .position(|g| g.kind == TrackKind::Video && g.pts_ns == video_start)
                            .unwrap();
                        let last = all
                            .iter()
                            .position(|g| g.kind == TrackKind::Video && g.pts_ns == video_end)
                            .unwrap_or(all.len());
                        at >= first && at < last
                    }
                    _ => f.pts_ns >= start * 1_000_000 && f.pts_ns < end * 1_000_000,
                })
                .map(key)
                .collect();
            let mut got: Vec<_> = window.iter().map(key).collect();
            expected.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, expected, "window {start}..{end}");
        }
    }

    /// Counts the bytes read through it.
    struct Counting<R> {
        inner: R,
        read: u64,
    }

    impl<R: Read> Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }

    impl<R: Seek> Seek for Counting<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    #[test]
    fn a_recording_without_key_frames_stops_soon_after_the_window() {
        // One key frame at the very start, none after it (`keyint=infinite`): no window past
        // the first seconds can begin.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("no-keys.ts");
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25:duration=60",
            ])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "1M"])
            .args(["-x264-params", "keyint=infinite:scenecut=0", "-f", "mpegts"])
            .arg(&path)
            .status()
            .expect("ffmpeg must be installed for tests");
        assert!(status.success());
        let index = TsIndex::open(&path).unwrap();
        let tracks: Vec<u64> = index.tracks.iter().map(|t| t.track_number).collect();
        let mut file = Counting {
            inner: File::open(&path).unwrap(),
            read: 0,
        };
        let err = index
            .read_frames(&mut file, 20_000, 24_000, &tracks)
            .unwrap_err();
        assert!(err.to_string().contains("no key frame"), "{err}");
        // Up to about 34 s of a 60 s file, never the rest of it.
        assert!(
            file.read < index.file_size * 3 / 4,
            "{} of {}",
            file.read,
            index.file_size
        );
    }

    #[test]
    fn a_window_beyond_the_read_limit_is_an_error_not_earlier_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = recording(dir.path());
        let index = TsIndex::open(&path).unwrap();
        let mut states: HashMap<u16, StreamState> = HashMap::new();
        for (stream, track) in index.streams.iter().zip(&index.tracks) {
            states.insert(stream.pid, StreamState::new(stream, track));
        }
        let mut file = File::open(&path).unwrap();
        // From the start of the file, 1 MiB at most: far from 30 s at 3 Mbit/s.
        let err = index
            .read_window(
                &mut file,
                0,
                30_000_000_000,
                34_000_000_000,
                &mut states,
                1 << 20,
            )
            .unwrap_err();
        assert!(err.to_string().contains("too far"), "{err}");
    }

    #[test]
    fn a_truehd_stream_gives_its_ac3_frames_only() {
        // One AC-3 frame (48 kHz, 192 kbit/s: 768 bytes), a TrueHD unit of 40 bytes, another
        // AC-3 frame.
        let mut ac3 = vec![0_u8; 768];
        ac3[..6].copy_from_slice(&[0x0B, 0x77, 0, 0, 0x14, 0x40]);
        let mut truehd = vec![0_u8; 40];
        truehd[1] = 20;
        let mut data = ac3.clone();
        data.extend_from_slice(&truehd);
        data.extend_from_slice(&ac3);
        let track = TsTrack {
            pid: 0x1100,
            stream_index: 1,
            kind: TrackKind::Audio,
            framing: Framing::Ac3InTrueHd,
            latm: None,
        };
        let mkv = MkvTrack {
            sample_rate: Some(48_000),
            ..track_of("ac3", &ac3).unwrap().1
        };
        let mut state = StreamState::new(&track, &mkv);
        state.audio_pts_ns = Some(0);
        let frames = state.cut_audio(data, 0, u64::MAX);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.data.len() == 768));
        assert_eq!(frames[1].pts_ns, 32_000_000);
    }

    #[test]
    fn an_adts_frame_cut_by_the_end_of_its_pes_keeps_its_time() {
        // Two 100-byte ADTS frames (48 kHz stereo), the second split over two PES.
        let mut frame = vec![0_u8; 100];
        frame[..7].copy_from_slice(&[0xFF, 0xF1, 0x4C, 0x80, 0x0C, 0x9F, 0xFC]);
        let mut first = frame.clone();
        first.extend_from_slice(&frame[..50]);
        let mut second = frame[50..].to_vec();
        second.extend_from_slice(&frame);
        let (_, mkv) = track_of("aac", &frame).unwrap();
        let track = TsTrack {
            pid: 0x101,
            stream_index: 1,
            kind: TrackKind::Audio,
            framing: Framing::Adts,
            latm: None,
        };
        let mut state = StreamState::new(&track, &mkv);
        state.audio_pts_ns = Some(0);
        let mut frames = state.cut_audio(first, 0, u64::MAX);
        // The second PES starts at the time of its first whole frame, the third overall.
        state.audio_pts_ns = Some(2 * 21_333_333);
        frames.extend(state.cut_audio(second, 0, u64::MAX));
        let times: Vec<u64> = frames.iter().map(|f| f.pts_ns).collect();
        assert_eq!(times, vec![0, 21_333_333, 42_666_666]);
        assert!(frames.iter().all(|f| f.data.len() == 93));
    }

    #[test]
    fn the_sound_read_alone_runs_to_the_end_of_a_long_window() {
        // About 25 MB: more than the reading allowed past the end of the video.
        let dir = tempfile::tempdir().unwrap();
        let path = recording_at(dir.path(), "5M");
        let index = TsIndex::open(&path).unwrap();
        assert!(
            index.file_size > AUDIO_TAIL_BYTES + (4 << 20),
            "{}",
            index.file_size
        );
        let audio: Vec<u64> = index
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .map(|t| t.track_number)
            .collect();
        let all: Vec<u64> = index.tracks.iter().map(|t| t.track_number).collect();
        let mut file = File::open(&path).unwrap();
        let expected: Vec<_> = index
            .read_frames(&mut file, 0, u64::MAX, &all)
            .unwrap()
            .iter()
            .filter(|f| f.kind == TrackKind::Audio)
            .map(key)
            .collect();
        let got: Vec<_> = index
            .read_frames(&mut file, 0, u64::MAX, &audio)
            .unwrap()
            .iter()
            .map(key)
            .collect();
        assert_eq!(got.len(), expected.len());
        assert_eq!(got, expected);
    }

    fn two_videos(dir: &Path) -> std::path::PathBuf {
        // MPEG-2 first (no browser plays it), H.264 second.
        let out = dir.join("two-videos.ts");
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25:duration=2",
            ])
            .args(["-map", "0:v", "-map", "0:v"])
            .args(["-c:v:0", "mpeg2video", "-c:v:1", "libx264", "-f", "mpegts"])
            .arg(&out)
            .status()
            .expect("ffmpeg must be installed for tests");
        assert!(status.success());
        out
    }

    #[test]
    fn the_video_played_is_one_the_browser_takes_as_is_when_there_is_one() {
        let dir = tempfile::tempdir().unwrap();
        let index = TsIndex::open(&two_videos(dir.path())).unwrap();
        let video = index.primary_video_track().unwrap();
        assert_eq!(video.codec, MkvCodec::H264);
    }

    #[test]
    fn a_place_already_known_keeps_its_first_offset() {
        let dir = tempfile::tempdir().unwrap();
        let index = TsIndex::open(&two_videos(dir.path())).unwrap();
        index.remember(0, 4096);
        assert_eq!(index.anchors.lock().unwrap().get(&0), Some(&0));
    }

    #[test]
    fn a_window_past_thirteen_hours_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("day.ts");
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi"])
            .args(["-i", "testsrc2=size=64x64:rate=1/20:duration=50400"])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "1"])
            .args(["-f", "mpegts"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let index = TsIndex::open(&path).unwrap();
        let mut file = File::open(&path).unwrap();
        let track = index.tracks[0].track_number;
        let start_ms = 50_000_000;
        let frames = index
            .read_frames(&mut file, start_ms, start_ms + 100_000, &[track])
            .unwrap();
        let times: Vec<u64> = frames.iter().map(|f| f.pts_ns / 1_000_000_000).collect();
        assert_eq!(times, [50_000, 50_020, 50_040, 50_060, 50_080]);
    }

    #[test]
    fn a_recording_of_unknown_length_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = two_videos(dir.path());
        let mut file = File::open(&path).unwrap();
        let size = file.metadata().unwrap().len();
        let mut program = ts::read_program(&mut file, size).unwrap();
        program.duration_seconds = None;
        let err = TsIndex::from_program(&program, size).unwrap_err();
        assert!(err.to_string().contains("length"), "{err}");
    }

    #[test]
    fn a_window_that_starts_after_the_last_picture_repeats_none_of_it() {
        // The sound runs 1.5 s longer than the video: the recording's last window starts
        // after its last picture.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long-sound.ts");
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25:duration=10",
            ])
            .args(["-f", "lavfi", "-i", "sine=sample_rate=48000:duration=11.5"])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25"])
            .args(["-c:a", "aac", "-f", "mpegts"])
            .arg(&path)
            .status()
            .expect("ffmpeg must be installed for tests");
        assert!(status.success());
        let index = TsIndex::open(&path).unwrap();
        assert!(index.duration_ms > 11_000, "{}", index.duration_ms);
        let video: Vec<u64> = index
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video)
            .map(|t| t.track_number)
            .collect();
        let mut file = File::open(&path).unwrap();
        let all = index.read_frames(&mut file, 0, u64::MAX, &video).unwrap();
        let mut joined = Vec::new();
        for (start, end) in [(0, 4_000), (4_000, 10_500), (10_500, u64::MAX)] {
            joined.extend(index.read_frames(&mut file, start, end, &video).unwrap());
        }
        assert_eq!(
            joined.iter().map(key).collect::<Vec<_>>(),
            all.iter().map(key).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_ac3_core_of_a_truehd_track_comes_after_a_sound_played_as_is() {
        // A TrueHD track (its AC-3 core served) listed before an AAC track: the AAC track is
        // the one played by default, as the players guess from the codec names.
        let dir = tempfile::tempdir().unwrap();
        let mut index = TsIndex::open(&recording(dir.path())).unwrap();
        let at = index
            .tracks
            .iter()
            .position(|t| t.kind == TrackKind::Audio)
            .unwrap();
        let aac = index.tracks[at].track_number;
        let mut core = index.tracks[at].clone();
        core.codec = MkvCodec::Ac3;
        core.track_number = 999;
        index.tracks.insert(at, core);
        let mut stream = index.streams[at].clone();
        stream.pid = 999;
        stream.framing = Framing::Ac3InTrueHd;
        index.streams.insert(at, stream);
        let primary = index
            .primary_audio_track_with_options(false, false)
            .unwrap();
        assert_eq!(primary.track_number, aac);
        // Alone, the AC-3 core is played.
        index.tracks.remove(at + 1);
        index.streams.remove(at + 1);
        let primary = index
            .primary_audio_track_with_options(false, false)
            .unwrap();
        assert_eq!(primary.track_number, 999);
    }

    #[test]
    fn mpeg_audio_frames_of_the_three_layers() {
        // (header, layer, length, samples, rate): MPEG-1 48 kHz, then MPEG-2 24 kHz.
        for (header, layer, len, samples, rate) in [
            ([0xFF, 0xFF, 0xC4, 0x00], 1, 384, 384, 48_000),
            ([0xFF, 0xFD, 0xA4, 0x00], 2, 576, 1152, 48_000),
            ([0xFF, 0xFB, 0x94, 0x00], 3, 384, 1152, 48_000),
            ([0xFF, 0xF3, 0x84, 0x00], 3, 192, 576, 24_000),
        ] {
            let frame = mpeg_audio_frame(&header, layer).unwrap();
            assert_eq!(
                (frame.len, frame.samples, frame.sample_rate, frame.channels),
                (len, samples, rate, 2),
                "layer {layer}"
            );
            for other in (1..=3).filter(|l| *l != layer) {
                assert!(mpeg_audio_frame(&header, other).is_none());
            }
        }
    }

    #[test]
    fn a_single_lpcm_surround_goes_to_both_sides_at_half_its_power() {
        // L R C S, 16 bits, 48 kHz, one sample of each.
        let mut data = vec![0, 8, 0x61, 0x40];
        for sample in [1000_i16, -1000, 500, 10_000] {
            data.extend(sample.to_be_bytes());
        }
        let frame = lpcm_frame(&data).unwrap();
        assert_eq!((frame.len, frame.samples()), (12, 1));
        let out: Vec<i16> = frame
            .reorder(&data[LPCM_HEADER..])
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_be_bytes(*b))
            .collect();
        assert_eq!(out, [1000, -1000, 500, 7071, 7071]);
        // Reserved layout, rate and sample size.
        for bad in [[0, 8, 0x21, 0x40], [0, 8, 0x62, 0x40], [0, 8, 0x61, 0x00]] {
            assert!(lpcm_frame(&bad).is_none());
        }
    }
}
