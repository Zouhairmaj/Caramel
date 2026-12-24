//! Playback capability rules shared by the HLS endpoints and the media DTOs.
//!
//! The HLS remuxer (`caramel-streamer`) copies streams (H.264, HEVC, AV1, VP9) into
//! CMAF/fMP4, re-encodes the video as H.264 only when a player asks for it (`?video=h264`,
//! `CAR-18`), and decodes AC-3, E-AC-3, DTS, and Dolby TrueHD audio to
//! Opus 5.1 (or Night Mode 2.0) in pure Rust when browsers cannot decode them.

use caramel_core::{MediaFile, MediaTrack, TrackKind};

/// Returns `true` if `codec` (canonical probe name) can be remuxed into HLS/fMP4 video:
/// H.264, HEVC, AV1 and VP9 are copied untouched (`avc1`, `hvc1`, `av01`, `vp09`).
#[must_use]
pub fn is_hls_video_codec(codec: &str) -> bool {
    is_universal_video_codec(codec)
        || matches!(
            codec.to_ascii_lowercase().as_str(),
            "av1" | "av01" | "vp9" | "vp09"
        )
}

/// Returns `true` for H.264 and HEVC, the video codecs (almost) every player decodes. AV1 and
/// VP9 remux too, but older TVs, Apple devices before the M3/A17 and some browsers cannot
/// decode them, so a version in H.264 / HEVC is preferred when a film has both.
#[must_use]
pub fn is_universal_video_codec(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "h264" | "avc" | "avc1" | "hevc" | "h265"
    )
}

/// Returns `true` if the server can decode `codec` (canonical probe name) and encode it again as
/// 8-bit H.264 for a player that cannot decode it (`CAR-18`): H.264 (10-bit), HEVC, AV1, VP9,
/// VP8, ProRes and MPEG-2 (DVD). MPEG-4 Part 2 (DivX/Xvid) and VC-1 cannot be decoded yet.
#[must_use]
pub fn is_transcodable_video_codec(codec: &str) -> bool {
    is_hls_video_codec(codec)
        || matches!(
            codec.to_ascii_lowercase().as_str(),
            "mpeg2video" | "mpeg2" | "mpeg1video" | "vp8" | "prores"
        )
}

/// The video track a fallback transcode (`?video=h264`) works on, like the streamer picks it:
/// the default track the decoders know, else the first one.
#[must_use]
pub fn transcode_video_track<'a>(
    tracks: impl IntoIterator<Item = &'a MediaTrack> + Clone,
    mp4: bool,
) -> Option<&'a MediaTrack> {
    let usable =
        |t: &&MediaTrack| t.kind == TrackKind::Video && is_transcodable_video_codec(&t.codec);
    if mp4 {
        // The MP4 reader keeps one video track only, whatever its default flag says: the
        // first one HLS can carry as is, else the first (`Mp4Index::open`).
        let video = |t: &&MediaTrack| t.kind == TrackKind::Video;
        return tracks
            .clone()
            .into_iter()
            .find(|t| video(t) && is_hls_video_codec(&t.codec))
            .or_else(|| tracks.into_iter().find(video))
            .filter(usable);
    }
    tracks
        .clone()
        .into_iter()
        .find(|t| t.is_default && usable(t))
        .or_else(|| tracks.into_iter().find(usable))
}

/// Whether the streamer can read `track` out of `file` to convert it (`?video=h264`): any
/// decodable track of a Matroska, WebM or MPEG-TS file, and of an MP4 file except MPEG-2 and VP8
/// (the MP4 reader does not know them). Used by the web media DTO and by the Jellyfin
/// `PlaybackInfo` alike.
#[must_use]
pub fn transcode_container_supports(file: &MediaFile, track: &MediaTrack) -> bool {
    let mkv = is_hls_container(file) || is_transport_stream(file) || is_webm_container(file);
    mkv || (is_mp4_container(file)
        && (is_hls_video_codec(&track.codec) || track.codec.eq_ignore_ascii_case("prores")))
}

/// Why this server must not transcode `track`, in words for the player; `None` when it may.
///
/// - Dolby Vision Profile 5 (IPT colours, no HDR10 base): the picture would come out wrong.
/// - Taller than `max_source_height` (1088 lines on ARM boards and NAS, see
///   `caramel_streamer::remux::video_transcode::max_source_height`): the decoder's 4K
///   reference pictures do not fit in the RAM of a small NAS, which would kill the server.
///
/// The media DTO uses it to offer `transcodeUrl` or not, and the HLS routes to refuse a
/// `?video=h264` typed by hand or sent by a client that ignores the DTO.
#[must_use]
pub fn video_transcode_refusal(
    track: &MediaTrack,
    max_source_height: Option<u32>,
) -> Option<&'static str> {
    if track.dv_profile == Some(5) {
        return Some("Dolby Vision Profile 5 video cannot be converted");
    }
    let too_tall = max_source_height
        .zip(track.height)
        .is_some_and(|(max, height)| i64::from(height) > i64::from(max));
    if too_tall {
        return Some("this video is too big to convert on this machine (1080p at most)");
    }
    None
}

/// Returns `true` if `codec` (canonical probe name) can be copied directly into fMP4/HLS
/// without server-side Opus decoding (AAC, AC-3, E-AC-3).
#[must_use]
pub fn is_hls_copy_audio_codec(codec: &str) -> bool {
    matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "aac" | "ac3" | "eac3" | "ec3"
    )
}

/// Returns `true` if `codec` (canonical probe name) can be remuxed or decoded to Opus
/// by the HLS/fMP4 audio pipeline (AAC, AC-3, E-AC-3, DTS, TrueHD).
#[must_use]
pub fn is_hls_audio_codec(codec: &str) -> bool {
    is_hls_copy_audio_codec(codec) || is_dts_audio_codec(codec) || is_truehd_audio_codec(codec)
}

/// Returns `true` for every sound that the HLS remux of a Matroska or MP4 file does not copy but
/// converts (to Opus, or AAC when the app asks), when the file has no track it copies or when the
/// viewer picks one. The same list as the streamer's `MkvCodec::needs_opus_conversion`.
#[must_use]
pub fn is_converted_audio_codec(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    is_dts_audio_codec(&c)
        || is_truehd_audio_codec(&c)
        || is_pcm_audio_codec(&c)
        || matches!(
            c.as_str(),
            "flac" | "alac" | "mp1" | "mp2" | "mp3" | "vorbis" | "opus"
        )
}

/// Returns `true` for uncompressed sound the remux decodes: `pcm` (Matroska) or the exact name
/// of the samples (`pcm_s24be`, QuickTime and MP4). Blu-ray LPCM, which only the MPEG-TS reader
/// knows, is not one.
#[must_use]
pub fn is_pcm_audio_codec(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    c == "pcm" || (c.starts_with("pcm_") && c != "pcm_bluray")
}

/// Returns `true` for a sound that Chrome and Edge do not play from an MP4 or QuickTime file,
/// Dolby and DTS aside (`CAR-388`, tried in Chromium 159): ALAC plays silent, without an error,
/// and so does PCM in 64-bit floats, big-endian 32 bits or signed 8 bits. They play the other
/// PCM kinds.
#[must_use]
pub fn browsers_need_conversion(codec: &str) -> bool {
    matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "alac" | "pcm_s8" | "pcm_s32be" | "pcm_f32be" | "pcm_f64be" | "pcm_f64le"
    )
}

/// Returns `true` for a WebM file, which browsers play directly.
#[must_use]
pub fn is_webm_container(file: &MediaFile) -> bool {
    file.container.trim().eq_ignore_ascii_case("webm")
}

/// Returns `true` for a Matroska file, which always plays through the HLS remuxer (MP4 files
/// play directly, and go through HLS only to convert Dolby audio, see `dto`).
#[must_use]
pub fn is_hls_container(file: &MediaFile) -> bool {
    matches!(
        file.container.trim().to_ascii_lowercase().as_str(),
        "mkv" | "matroska"
    )
}

/// Returns `true` for an MPEG transport stream (`.ts`, `.mts`, `.m2ts`, `CAR-104`), which
/// browsers cannot play directly: the web player plays it through the HLS remuxer. Jellyfin
/// apps keep playing it directly.
#[must_use]
pub fn is_transport_stream(file: &MediaFile) -> bool {
    matches!(
        file.container.trim().to_ascii_lowercase().as_str(),
        "ts" | "m2ts" | "mts"
    )
}

/// Returns `true` for an AVI file (`.avi`, `.divx`, `CAR-105`). Browsers do not play it and the
/// HLS remuxer cannot read it: only apps that open AVI files themselves play it.
#[must_use]
pub fn is_avi_container(file: &MediaFile) -> bool {
    file.container.trim().eq_ignore_ascii_case("avi")
}

/// Returns `true` for a sound track of a TS recording that the HLS remux plays: a format it
/// reads ([`is_ts_remux_audio_codec`]), and for AAC in LATM, settings it can read. The probe
/// gives no channel count to a LATM track whose settings it cannot read, and the TS reader,
/// which uses the same code, leaves that track out.
#[must_use]
pub fn is_ts_remux_audio_track(track: &MediaTrack) -> bool {
    track.kind == TrackKind::Audio
        && is_ts_remux_audio_codec(&track.codec)
        && !(is_latm_codec(&track.codec) && track.channels.is_none())
}

fn is_latm_codec(codec: &str) -> bool {
    codec.trim().eq_ignore_ascii_case("aac_latm")
}

/// Returns `true` for a sound track of a TS recording that the HLS remux copies as it is.
#[must_use]
pub fn is_ts_copied_audio_track(track: &MediaTrack) -> bool {
    is_ts_remux_audio_track(track)
        && (is_hls_copy_audio_codec(&track.codec) || is_latm_codec(&track.codec))
}

/// Returns `true` for a sound format the HLS remux reads from a TS recording (copied, or
/// converted to Opus): AAC in ADTS or LATM, Dolby Digital (Plus), DTS, the AC-3 core of a
/// Blu-ray TrueHD track, MPEG audio of any layer, Blu-ray LPCM.
#[must_use]
pub fn is_ts_remux_audio_codec(codec: &str) -> bool {
    matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "aac"
            | "aac_latm"
            | "ac3"
            | "eac3"
            | "dts"
            | "truehd"
            | "mp1"
            | "mp2"
            | "mp3"
            | "pcm_bluray"
    )
}

/// The sound of a TS recording that plays when the viewer picks none, as the TS reader picks
/// it (`TsIndex::primary_audio_track_with_options`): among the tracks it reads, the first one
/// it copies, else the first one. `tracks` are those of one file.
#[must_use]
pub fn ts_default_audio_track<'a>(
    tracks: impl IntoIterator<Item = &'a MediaTrack>,
) -> Option<&'a MediaTrack> {
    let mut audio: Vec<&MediaTrack> = tracks
        .into_iter()
        .filter(|t| is_ts_remux_audio_track(t))
        .collect();
    audio.sort_by_key(|t| t.stream_index);
    audio
        .iter()
        .find(|t| is_ts_copied_audio_track(t))
        .or_else(|| audio.first())
        .copied()
}

/// Returns `true` for an MP4-family file (`.mp4`, `.m4v`, `.mov`).
#[must_use]
pub fn is_mp4_container(file: &MediaFile) -> bool {
    matches!(
        file.container.trim().to_ascii_lowercase().as_str(),
        "mp4" | "m4v" | "mov"
    )
}

/// Stream-index offset applied to virtual Night Mode / Clear Dialogue audio tracks in Jellyfin
/// `MediaStreams` and `PlaybackInfo` (`virtual_index = NIGHT_MODE_STREAM_INDEX_OFFSET + real_stream_index`).
pub const NIGHT_MODE_STREAM_INDEX_OFFSET: i32 = 1000;

/// Returns `true` for Dolby Digital (AC-3) or Dolby Digital Plus (E-AC-3), which most
/// browsers cannot decode: the HLS remuxer converts them to Opus for those browsers.
#[must_use]
pub fn is_dolby_audio_codec(codec: &str) -> bool {
    matches!(codec.to_ascii_lowercase().as_str(), "ac3" | "eac3" | "ec3")
}

/// Returns `true` for DTS / DTS-HD MA / DTS-HD HRA / DTS:X audio codecs (`CAR-88`).
#[must_use]
pub fn is_dts_audio_codec(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    c == "dts"
        || c == "dca"
        || c == "dtsc"
        || c == "dtshd"
        || c == "dts-hd"
        || c == "dts_hd"
        || c == "dtsx"
        || c == "dts:x"
        || c == "dts-x"
        || c.starts_with("dts-hd ")
        || c.starts_with("dts_hd_")
}

/// Returns `true` for Dolby TrueHD / MLP lossless audio codecs (`CAR-88`).
#[must_use]
pub fn is_truehd_audio_codec(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    c == "truehd" || c == "mlp" || c == "true-hd" || c == "true_hd"
}

/// Returns the default (or first) audio track of `file_id`, regardless of browser HLS compatibility.
#[must_use]
pub fn default_audio_track(file_id: uuid::Uuid, tracks: &[MediaTrack]) -> Option<&MediaTrack> {
    let mut audio: Vec<&MediaTrack> = tracks
        .iter()
        .filter(|t| t.media_file_id == file_id && t.kind == TrackKind::Audio)
        .collect();
    audio.sort_by_key(|t| t.stream_index);
    audio
        .iter()
        .find(|t| t.is_default)
        .or_else(|| audio.first())
        .copied()
}

/// Returns `true` if `codec` (canonical probe name) can be decoded in pure Rust by the
/// Night Mode / Clear Dialogue pipeline (`CAR-89`): AC-3, E-AC-3, DTS, TrueHD, AAC, FLAC,
/// ALAC, MP3, Vorbis, PCM, and Opus.
#[must_use]
pub fn is_night_mode_audio_codec(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    matches!(
        c.as_str(),
        "ac3"
            | "eac3"
            | "ec3"
            | "aac"
            | "aac_latm"
            | "mp4a"
            | "flac"
            | "alac"
            | "mp3"
            | "vorbis"
            | "opus"
            | "pcm"
    ) || c.starts_with("pcm_")
        || is_dts_audio_codec(codec)
        || is_truehd_audio_codec(codec)
}

/// Returns `true` if `track` is eligible for a virtual Night Mode / Clear Dialogue sibling track:
/// AC-3, E-AC-3, DTS, TrueHD, AAC (1..=8 ch via `rusty_aac`), FLAC, MP3, Vorbis, PCM, Opus
/// with any channel count (`>= 1` or unknown).
#[must_use]
pub fn supports_night_mode_track(track: &MediaTrack) -> bool {
    if track.kind != TrackKind::Audio || !is_night_mode_audio_codec(&track.codec) {
        return false;
    }
    track.channels.is_none_or(|c| c >= 1)
}

/// Human-readable display title for a virtual Night Mode audio track (`"{Lang} — Mode Nuit (2.0)"`).
#[must_use]
pub fn night_mode_display_title(language: Option<&str>) -> String {
    let lang = language
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("und"))
        .map_or_else(|| "Audio".to_owned(), str::to_ascii_uppercase);
    format!("{lang} — Mode Nuit (2.0)")
}

/// Returns `true` for audio that browsers and Jellyfin apps decode themselves inside an MP4
/// played directly (no server work): AAC, MP3, Opus and FLAC.
#[must_use]
pub fn is_direct_play_audio_codec(codec: &str) -> bool {
    matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "aac" | "mp4a" | "mp3" | ".mp3" | "opus" | "flac"
    )
}

/// Ranks how well a file plays: playable video counts most (H.264 / HEVC above AV1 / VP9,
/// which fewer devices decode), then playable audio, and the container breaks ties: a
/// Matroska file first (usually the fuller version: more tracks, the remuxer reads it best),
/// a transport stream last (no player seeks in it as well, and few apps play it as is). A
/// transport stream of unknown length does not play over HLS: nothing in it counts. Nor does an
/// AVI, which browsers and the HLS remuxer cannot read.
///
/// A Matroska file goes through the HLS remuxer, so it is judged by what the remuxer
/// carries. An MP4 plays directly (CAR-35): its audio counts when players decode it
/// themselves (MP3, Opus, FLAC, most PCM) or the remux converts it (ALAC), but less than
/// audio the HLS remux also carries (AAC,
/// AC-3, E-AC-3, DTS, TrueHD), which keeps its sound in a video conversion, in Jellyfin
/// remuxes and on players without Opus. Sound the remux of a Matroska file only converts
/// (FLAC, Opus…) counts as little.
fn playback_rank(file: &MediaFile, tracks: &[MediaTrack]) -> u8 {
    let mp4 = is_mp4_container(file);
    let ts = is_transport_stream(file);
    if is_avi_container(file) || ts && file.duration_seconds.is_none() {
        return 0;
    }
    let mut video = 0u8;
    // 2: the remuxer carries it (and so do players), 1: only players decode it, or the remuxer
    // converts it, 0: none.
    let mut audio = 0u8;
    for track in tracks.iter().filter(|t| t.media_file_id == file.id) {
        match track.kind {
            TrackKind::Video => {
                let score = if is_universal_video_codec(&track.codec) {
                    2
                } else {
                    u8::from(is_hls_video_codec(&track.codec))
                };
                video = video.max(score);
            }
            TrackKind::Audio => {
                let score =
                    if is_hls_audio_codec(&track.codec) || ts && is_ts_remux_audio_track(track) {
                        2
                    } else {
                        u8::from(if mp4 {
                            is_direct_play_audio_codec(&track.codec)
                                || track.codec.eq_ignore_ascii_case("alac")
                                || is_pcm_audio_codec(&track.codec)
                        } else {
                            is_converted_audio_codec(&track.codec)
                        })
                    };
                audio = audio.max(score);
            }
            TrackKind::Subtitle => {}
        }
    }
    let container = if ts {
        0
    } else {
        1 + u8::from(is_hls_container(file))
    };
    video * 12 + audio * 3 + container
}

/// The audio track the HLS remuxer carries for a file, chosen as the remuxer chooses it: the
/// first default track it can copy, else the first track it can copy. `None` when the file
/// has no such track (the HLS stream would then be silent).
#[must_use]
pub fn hls_audio_track(file_id: uuid::Uuid, tracks: &[MediaTrack]) -> Option<&MediaTrack> {
    let mut audio: Vec<&MediaTrack> = tracks
        .iter()
        .filter(|t| {
            t.media_file_id == file_id
                && t.kind == TrackKind::Audio
                && is_hls_copy_audio_codec(&t.codec)
        })
        .collect();
    audio.sort_by_key(|t| t.stream_index);
    audio
        .iter()
        .find(|t| t.is_default)
        .or_else(|| audio.first())
        .copied()
}

/// Picks the file to play for a media item that has several versions: the first file
/// (in scan order) with the best rank (`playback_rank`), so a version with playable
/// audio wins over one whose sound no player gets, and Matroska wins between equals.
/// Used by the HLS, Direct Play and DTO paths so they all describe and serve the same
/// file.
#[must_use]
pub fn preferred_playback_file<'a>(
    files: &'a [MediaFile],
    tracks: &[MediaTrack],
) -> Option<&'a MediaFile> {
    let mut best: Option<(&MediaFile, u8)> = None;
    for file in files {
        let rank = playback_rank(file, tracks);
        if best.is_none_or(|(_, best_rank)| rank > best_rank) {
            best = Some((file, rank));
        }
    }
    best.map(|(file, _)| file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    fn file(path: &str) -> MediaFile {
        let container = path.rsplit('.').next().unwrap_or("mkv").to_owned();
        MediaFile {
            id: Uuid::new_v4(),
            media_item_id: Uuid::nil(),
            path: path.to_owned(),
            size_bytes: 1,
            container,
            duration_seconds: None,
            bitrate_bps: None,
            modified_at: Utc::now(),
            created_at: Utc::now(),
        }
    }

    fn track(file: &MediaFile, kind: TrackKind, codec: &str) -> MediaTrack {
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: file.id,
            stream_index: 0,
            kind,
            codec: codec.to_owned(),
            language: None,
            title: None,
            is_default: true,
            is_forced: false,
            width: None,
            height: None,
            hdr_format: None,
            dv_profile: None,
            channels: None,
            bitrate_bps: None,
            atmos: false,
            external_path: None,
        }
    }

    #[test]
    fn transcode_is_refused_for_dolby_vision_5_and_for_4k_on_small_machines() {
        let f = file("/m/film.mkv");
        let nas = Some(1088);
        let mut video = track(&f, TrackKind::Video, "hevc");
        video.height = Some(1080);
        assert_eq!(video_transcode_refusal(&video, nas), None);
        // 1920x1088 is how some encoders store 1080p.
        video.height = Some(1088);
        assert_eq!(video_transcode_refusal(&video, nas), None);
        video.height = Some(2160);
        assert!(video_transcode_refusal(&video, nas).is_some());
        // A desktop-class machine has no limit.
        assert_eq!(video_transcode_refusal(&video, None), None);
        // Unknown height: the streamer checks the decoded picture itself.
        video.height = None;
        assert_eq!(video_transcode_refusal(&video, nas), None);
        video.dv_profile = Some(5);
        assert!(video_transcode_refusal(&video, None).is_some());
        video.dv_profile = Some(8);
        assert_eq!(video_transcode_refusal(&video, None), None);
    }

    #[test]
    fn transcode_picks_the_default_decodable_video_track() {
        let f = file("/m/film.mkv");
        let mut cover = track(&f, TrackKind::Video, "mjpeg");
        cover.is_default = true;
        let mut first = track(&f, TrackKind::Video, "mpeg2video");
        first.is_default = false;
        let mut main = track(&f, TrackKind::Video, "hevc");
        main.is_default = true;
        let audio = track(&f, TrackKind::Audio, "ac3");
        let tracks = vec![cover.clone(), first.clone(), main.clone(), audio];
        assert_eq!(
            transcode_video_track(&tracks, false).map(|t| t.id),
            Some(main.id)
        );
        let tracks = vec![cover, first.clone()];
        assert_eq!(
            transcode_video_track(&tracks, false).map(|t| t.id),
            Some(first.id)
        );
    }

    #[test]
    fn transcode_follows_the_mp4_reader_which_keeps_the_first_video_track() {
        let f = file("/m/film.mp4");
        let mut sdr = track(&f, TrackKind::Video, "hevc");
        sdr.is_default = false;
        let mut dolby = track(&f, TrackKind::Video, "hevc");
        dolby.is_default = true;
        dolby.dv_profile = Some(5);
        // MP4: the first track is the one read, default or not. Matroska: the default one.
        let tracks = vec![sdr.clone(), dolby.clone()];
        assert_eq!(
            transcode_video_track(&tracks, true).map(|t| t.id),
            Some(sdr.id)
        );
        assert_eq!(
            transcode_video_track(&tracks, false).map(|t| t.id),
            Some(dolby.id)
        );
        let tracks = vec![dolby.clone(), sdr];
        assert_eq!(
            transcode_video_track(&tracks, true).map(|t| t.id),
            Some(dolby.id)
        );
        // A first track HLS cannot carry gives way to one it can, as in the reader.
        let old = track(&f, TrackKind::Video, "mpeg2video");
        let main = track(&f, TrackKind::Video, "h264");
        let tracks = vec![old, main.clone()];
        assert_eq!(
            transcode_video_track(&tracks, true).map(|t| t.id),
            Some(main.id)
        );
    }

    #[test]
    fn mp4_with_direct_play_audio_is_not_judged_by_the_remuxer() {
        // MP3 / Opus / FLAC in an MP4 play directly: the MP4 beats a Matroska whose only
        // sound no player gets (before, the MP4 counted as silent and the Matroska won).
        for codec in ["mp3", "opus", "flac"] {
            let mkv = file("/m/a.mkv");
            let mp4 = file("/m/b.mp4");
            let tracks = vec![
                track(&mkv, TrackKind::Video, "h264"),
                track(&mkv, TrackKind::Audio, "wma"),
                track(&mp4, TrackKind::Video, "h264"),
                track(&mp4, TrackKind::Audio, codec),
            ];
            let files = [mkv, mp4];
            assert_eq!(
                preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
                Some("/m/b.mp4"),
                "{codec}"
            );
        }
    }

    #[test]
    fn a_sound_the_server_converts_beats_one_nobody_plays() {
        for codec in ["flac", "alac", "opus", "vorbis", "mp3", "pcm", "pcm_s16le"] {
            let silent = file("/m/a.mkv");
            let converted = file("/m/b.mkv");
            let copied = file("/m/c.mkv");
            let mut tracks = Vec::new();
            for (f, codec) in [(&silent, "wma"), (&converted, codec), (&copied, "aac")] {
                tracks.push(track(f, TrackKind::Video, "h264"));
                tracks.push(track(f, TrackKind::Audio, codec));
            }
            let picked = |files: &[MediaFile]| {
                preferred_playback_file(files, &tracks).map(|f| f.path.clone())
            };
            let two = [silent.clone(), converted.clone()];
            assert_eq!(picked(&two).as_deref(), Some("/m/b.mkv"), "{codec}");
            let all = [silent, converted, copied];
            assert_eq!(picked(&all).as_deref(), Some("/m/c.mkv"), "{codec}");
        }
    }

    #[test]
    fn mp4_with_audio_the_remuxer_carries_beats_one_with_opus_only() {
        let opus = file("/m/a.mp4");
        let aac = file("/m/b.mp4");
        let tracks = vec![
            track(&opus, TrackKind::Video, "h264"),
            track(&opus, TrackKind::Audio, "opus"),
            track(&aac, TrackKind::Video, "h264"),
            track(&aac, TrackKind::Audio, "aac"),
        ];
        let files = [opus, aac];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/b.mp4")
        );
    }

    #[test]
    fn matroska_still_wins_between_equals() {
        let mp4 = file("/m/a.mp4");
        let mkv = file("/m/b.mkv");
        let tracks = vec![
            track(&mp4, TrackKind::Video, "hevc"),
            track(&mp4, TrackKind::Audio, "opus"),
            track(&mkv, TrackKind::Video, "hevc"),
            track(&mkv, TrackKind::Audio, "eac3"),
        ];
        let files = [mp4, mkv];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/b.mkv")
        );
    }

    #[test]
    fn prefers_the_version_with_remuxable_audio() {
        let unsupported_only = file("/m/wma.mkv");
        let with_ac3 = file("/m/multi.mkv");
        let tracks = vec![
            track(&unsupported_only, TrackKind::Video, "hevc"),
            track(&unsupported_only, TrackKind::Audio, "wma"),
            track(&with_ac3, TrackKind::Video, "hevc"),
            track(&with_ac3, TrackKind::Audio, "wma"),
            track(&with_ac3, TrackKind::Audio, "ac3"),
        ];
        let files = [unsupported_only, with_ac3];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/multi.mkv")
        );
    }

    #[test]
    fn a_recording_is_picked_only_when_it_plays_better() {
        let picked = |ts_seconds: Option<f64>, ts_codec: &str, other: &str, codec: &str| {
            let mut ts = file("/m/a.ts");
            ts.duration_seconds = ts_seconds;
            let other = file(other);
            let tracks = [
                track(&ts, TrackKind::Video, ts_codec),
                track(&ts, TrackKind::Audio, "aac"),
                track(&other, TrackKind::Video, codec),
                track(&other, TrackKind::Audio, "aac"),
            ];
            let files = [ts, other];
            preferred_playback_file(&files, &tracks).map(|f| f.path.clone())
        };
        let hour = Some(3_600.0);
        assert_eq!(
            picked(hour, "h264", "/m/b.mp4", "h264").unwrap(),
            "/m/b.mp4"
        );
        assert_eq!(
            picked(hour, "h264", "/m/b.mkv", "h264").unwrap(),
            "/m/b.mkv"
        );
        assert_eq!(picked(hour, "h264", "/m/b.mp4", "av1").unwrap(), "/m/a.ts");
        // A recording of unknown length does not play in the web player.
        assert_eq!(picked(None, "h264", "/m/b.mp4", "av1").unwrap(), "/m/b.mp4");
        // Its sound does not count either: the server converts the other version's picture.
        assert_eq!(
            picked(None, "h264", "/m/b.mkv", "mpeg2video").unwrap(),
            "/m/b.mkv"
        );
    }

    #[test]
    fn an_avi_is_picked_only_without_another_version() {
        let avi = file("/m/a.avi");
        let other = file("/m/b.mp4");
        let tracks = [
            track(&avi, TrackKind::Video, "h264"),
            track(&avi, TrackKind::Audio, "ac3"),
            track(&other, TrackKind::Video, "av1"),
        ];
        let files = [avi, other];
        let picked = |files: &[MediaFile]| {
            preferred_playback_file(files, &tracks).map(|f| f.container.clone())
        };
        assert_eq!(picked(&files).as_deref(), Some("mp4"));
        assert_eq!(picked(&files[..1]).as_deref(), Some("avi"));
    }

    #[test]
    fn keeps_scan_order_when_versions_rank_equally() {
        let first = file("/m/a.mkv");
        let second = file("/m/b.mkv");
        let tracks = vec![
            track(&first, TrackKind::Video, "h264"),
            track(&first, TrackKind::Audio, "aac"),
            track(&second, TrackKind::Video, "hevc"),
            track(&second, TrackKind::Audio, "eac3"),
        ];
        let files = [first, second];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/a.mkv")
        );
        assert!(preferred_playback_file(&[], &tracks).is_none());
    }

    #[test]
    fn prefers_complete_playback_over_the_container() {
        let mkv = file("/m/a.mkv");
        let mp4 = file("/m/b.mp4");
        let tracks = vec![
            track(&mkv, TrackKind::Video, "hevc"),
            track(&mkv, TrackKind::Audio, "wma"),
            track(&mp4, TrackKind::Video, "h264"),
            track(&mp4, TrackKind::Audio, "aac"),
        ];
        let files = [mkv, mp4];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/b.mp4")
        );
    }

    #[test]
    fn prefers_playable_video_over_the_container() {
        let mkv = file("/m/a.mkv");
        let mp4 = file("/m/b.mp4");
        let tracks = vec![
            track(&mkv, TrackKind::Video, "mpeg2video"),
            track(&mkv, TrackKind::Audio, "aac"),
            track(&mp4, TrackKind::Video, "h264"),
            track(&mp4, TrackKind::Audio, "aac"),
        ];
        let files = [mkv, mp4];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/b.mp4")
        );
    }

    #[test]
    fn prefers_h264_over_av1_when_a_film_has_both() {
        let mkv = file("/m/a.mkv");
        let mp4 = file("/m/b.mp4");
        let tracks = vec![
            track(&mkv, TrackKind::Video, "av1"),
            track(&mkv, TrackKind::Audio, "aac"),
            track(&mp4, TrackKind::Video, "h264"),
            track(&mp4, TrackKind::Audio, "aac"),
        ];
        let files = [mkv, mp4];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/b.mp4")
        );
    }

    #[test]
    fn keeps_a_matroska_version_when_both_play_equally() {
        let mp4 = file("/m/a.mp4");
        let mkv = file("/m/b.mkv");
        let tracks = vec![
            track(&mp4, TrackKind::Video, "h264"),
            track(&mp4, TrackKind::Audio, "aac"),
            track(&mkv, TrackKind::Video, "hevc"),
            track(&mkv, TrackKind::Audio, "ac3"),
        ];
        let files = [mp4, mkv];
        assert_eq!(
            preferred_playback_file(&files, &tracks).map(|f| f.path.as_str()),
            Some("/m/b.mkv")
        );
    }

    #[test]
    fn classifies_codecs() {
        assert!(is_hls_audio_codec("AC3"));
        assert!(is_hls_audio_codec("eac3"));
        assert!(is_hls_audio_codec("dts"));
        assert!(is_hls_audio_codec("dtshd"));
        assert!(is_hls_audio_codec("dts:x"));
        assert!(is_hls_audio_codec("truehd"));
        assert!(is_hls_audio_codec("mlp"));
        assert!(!is_hls_audio_codec("wma"));
        assert!(is_hls_video_codec("hevc"));
        assert!(is_hls_video_codec("av1"));
        assert!(is_hls_video_codec("vp9"));
        assert!(!is_hls_video_codec("mpeg2video"));
        assert!(!is_hls_video_codec("vc1"));
        assert!(is_universal_video_codec("h264"));
        assert!(!is_universal_video_codec("av1"));

        for codec in [
            "ac3",
            "eac3",
            "aac",
            "flac",
            "mp3",
            "vorbis",
            "opus",
            "pcm",
            "pcm_s16le",
            "alac",
            "dts",
            "dca",
            "dtshd",
            "dts:x",
            "truehd",
            "mlp",
        ] {
            assert!(
                is_night_mode_audio_codec(codec),
                "expected {codec} to support night mode"
            );
        }
        assert!(!is_night_mode_audio_codec("wma"));
    }
}
