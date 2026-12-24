//! Can the client of a Jellyfin `PlaybackInfo` decode the video of a file? (`CAR-173`)
//!
//! Jellyfin apps describe what they decode in the `DeviceProfile` of the request body:
//! `DirectPlayProfiles` name the video codecs, `CodecProfiles` add conditions per codec (size,
//! bit depth, profile, HDR range). When the video breaks one of them, `PlaybackInfo` hands the
//! app the fallback H.264 conversion (`?video=h264`) instead of the original file.
//!
//! The rules follow Jellyfin's `ConditionProcessor`, on what Caramel knows about a track. Caramel
//! does not store the codec profile, level, bit depth or reference frames of a track, so a
//! condition on a value it does not know passes (the file is sent as before), with two
//! exceptions: an HDR track is 10-bit (`Main 10` in HEVC, `High 10` in H.264), and a condition
//! that only accepts the profile `none` refuses every stream. Jellyfin for Android TV writes
//! "this codec is not decoded here" that way, while listing every codec in `DirectPlayProfiles`.
//!
//! A client that sends no `DeviceProfile`, or no video `DirectPlayProfiles`, keeps the original
//! file: Caramel does not guess. The `Container` of `DirectPlayProfiles` is not checked either
//! (a codec listed for any container counts): Caramel only converts what the app cannot decode,
//! not what it would rather get in another container.

use caramel_core::{HdrFormat, MediaTrack};
use serde_json::Value;

/// The Jellyfin name of a video codec (`hevc`, `h264`…), with the other spellings clients use.
fn canonical_codec(codec: &str) -> String {
    let c = codec.trim().to_ascii_lowercase();
    match c.as_str() {
        "h265" | "hvc1" | "hev1" => "hevc".to_owned(),
        "avc" | "avc1" => "h264".to_owned(),
        "av01" => "av1".to_owned(),
        "vp09" => "vp9".to_owned(),
        "mpeg2" => "mpeg2video".to_owned(),
        "wvc1" => "vc1".to_owned(),
        _ => c,
    }
}

/// The Jellyfin container names a file container answers to.
fn container_names(container: &str) -> &'static [&'static str] {
    match container.trim().to_ascii_lowercase().as_str() {
        "mkv" | "matroska" => &["mkv", "matroska"],
        "webm" => &["webm", "mkv", "matroska"],
        "mp4" => &["mp4", "m4v"],
        "m4v" => &["m4v", "mp4"],
        "mov" => &["mov", "mp4"],
        "ts" | "m2ts" => &["ts", "mpegts", "m2ts"],
        "avi" => &["avi"],
        _ => &[],
    }
}

/// A field of a JSON object, its name matched case-insensitively (Jellyfin clients differ).
pub(crate) fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

fn str_field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    field(value, name).and_then(Value::as_str).map(str::trim)
}

fn array_field<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    field(value, name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Whether a comma-separated list (`"hevc,h264"`) is empty (no restriction) or names one of
/// `wanted` once passed through `normalize`.
fn list_allows(list: Option<&str>, wanted: &[&str], normalize: impl Fn(&str) -> String) -> bool {
    let Some(list) = list.filter(|l| !l.is_empty()) else {
        return true;
    };
    list.split(',').map(str::trim).any(|item| {
        let item = normalize(item);
        wanted.iter().any(|w| item == *w)
    })
}

/// A video `DirectPlayProfiles` or `CodecProfiles` entry: `Type` is `Video` or missing.
fn is_video_entry(entry: &Value) -> bool {
    str_field(entry, "Type").is_none_or(|t| t.eq_ignore_ascii_case("video"))
}

/// What Caramel knows of a video track, in the terms of a `DeviceProfile` condition.
struct VideoFacts {
    codec: String,
    width: Option<i64>,
    height: Option<i64>,
    bit_depth: Option<i64>,
    /// Lowercase, without spaces (`main10`).
    profile: Option<&'static str>,
    /// The range the track is shown as; `None` for Dolby Vision, which `PlaybackInfo`
    /// handles on its own.
    range: Option<&'static str>,
}

impl VideoFacts {
    /// The ways the client can see `track`, best first: an HDR10+ track is also plain HDR10.
    /// The client decodes the track when it accepts one of them under every condition.
    fn candidates(track: &MediaTrack) -> Vec<Self> {
        let codec = canonical_codec(&track.codec);
        let hdr = track
            .hdr_format
            .is_some_and(|f| !matches!(f, HdrFormat::Sdr));
        let profile = match (codec.as_str(), hdr) {
            ("hevc", true) => Some("main10"),
            ("h264", true) => Some("high10"),
            _ => None,
        };
        let ranges: &[Option<&'static str>] = match track.hdr_format {
            None | Some(HdrFormat::Sdr) => &[Some("sdr")],
            Some(HdrFormat::Hdr10) => &[Some("hdr10")],
            Some(HdrFormat::Hdr10Plus) => &[Some("hdr10plus"), Some("hdr10")],
            Some(HdrFormat::Hlg) => &[Some("hlg")],
            Some(HdrFormat::DolbyVision) => &[None],
        };
        ranges
            .iter()
            .map(|&range| Self {
                codec: codec.clone(),
                width: track.width.map(i64::from),
                height: track.height.map(i64::from),
                bit_depth: hdr.then_some(10),
                profile,
                range,
            })
            .collect()
    }

    /// The picture of the fallback conversion: 8-bit SDR H.264, High profile
    /// (`caramel_streamer::remux::video_transcode`), `width`×`height`.
    fn h264_output(width: u32, height: u32) -> Self {
        Self {
            codec: "h264".to_owned(),
            width: Some(i64::from(width)),
            height: Some(i64::from(height)),
            bit_depth: Some(8),
            profile: Some("high"),
            range: Some("sdr"),
        }
    }
}

/// The `ProfileCondition` properties Caramel can check; every other one passes.
#[derive(Clone, Copy)]
enum Property {
    Width,
    Height,
    VideoBitDepth,
    VideoProfile,
    VideoRangeType,
}

impl Property {
    fn of(condition: &Value) -> Option<Self> {
        let name = str_field(condition, "Property")?;
        [
            ("Width", Self::Width),
            ("Height", Self::Height),
            ("VideoBitDepth", Self::VideoBitDepth),
            ("VideoProfile", Self::VideoProfile),
            ("VideoRangeType", Self::VideoRangeType),
        ]
        .into_iter()
        .find_map(|(n, p)| n.eq_ignore_ascii_case(name).then_some(p))
    }

    /// The Jellyfin `TranscodeReason` of a broken condition on this property.
    const fn reason(self) -> &'static str {
        match self {
            Self::Width | Self::Height => "VideoResolutionNotSupported",
            Self::VideoBitDepth => "VideoBitDepthNotSupported",
            Self::VideoProfile => "VideoProfileNotSupported",
            Self::VideoRangeType => "VideoRangeTypeNotSupported",
        }
    }
}

/// One `ProfileCondition`, checked against `facts`: the property it breaks, `None` when it
/// holds. A property or a value Caramel does not know holds.
fn broken_property(condition: &Value, facts: &VideoFacts) -> Option<Property> {
    let property = Property::of(condition)?;
    let op = str_field(condition, "Condition")?.to_ascii_lowercase();
    let value = str_field(condition, "Value").unwrap_or_default();
    let holds = match property {
        Property::Width => number_holds(&op, value, facts.width),
        Property::Height => number_holds(&op, value, facts.height),
        Property::VideoBitDepth => number_holds(&op, value, facts.bit_depth),
        Property::VideoProfile => profile_holds(&op, value, facts.profile),
        Property::VideoRangeType => facts
            .range
            .is_none_or(|range| string_holds(&op, value, range, |t| t.to_ascii_lowercase())),
    };
    (!holds).then_some(property)
}

fn number_holds(op: &str, value: &str, actual: Option<i64>) -> bool {
    let (Some(actual), Ok(expected)) = (actual, value.parse::<i64>()) else {
        return true;
    };
    match op {
        "equals" => actual == expected,
        "notequals" => actual != expected,
        "lessthanequal" => actual <= expected,
        "greaterthanequal" => actual >= expected,
        _ => true,
    }
}

/// `Equals`, `EqualsAny` and `NotEquals` on a `|`-separated list, after `normalize`.
fn string_holds(op: &str, value: &str, actual: &str, normalize: impl Fn(&str) -> String) -> bool {
    let listed = value
        .split('|')
        .map(|t| normalize(t.trim()))
        .any(|t| t == actual);
    match op {
        "equals" | "equalsany" => listed,
        "notequals" => !listed,
        _ => true,
    }
}

fn normalize_profile(profile: &str) -> String {
    profile
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// A `VideoProfile` condition. Unknown profile: passes, unless the condition accepts nothing
/// but `none`, the way Jellyfin for Android TV marks a codec the device does not decode.
fn profile_holds(op: &str, value: &str, actual: Option<&str>) -> bool {
    match actual {
        Some(actual) => string_holds(op, value, actual, normalize_profile),
        None => {
            let only_none = value
                .split('|')
                .map(|t| normalize_profile(t.trim()))
                .filter(|t| !t.is_empty())
                .all(|t| t == "none");
            !(matches!(op, "equals" | "equalsany") && only_none)
        }
    }
}

/// Why the client of a `PlaybackInfo` body cannot decode `track` (the video of a file stored
/// in `container`), as a Jellyfin `TranscodeReason`; `None` when it can, or when its
/// `DeviceProfile` says nothing about video.
pub(crate) fn video_refusal(
    body: &Value,
    track: &MediaTrack,
    container: &str,
) -> Option<&'static str> {
    let profile = field(body, "DeviceProfile")?;
    // `None` as soon as one way of seeing the track passes every rule; else the first reason.
    let reasons: Vec<&'static str> = VideoFacts::candidates(track)
        .iter()
        .map(|facts| refusal(profile, facts, container, &["DirectPlayProfiles"]))
        .collect::<Option<_>>()?;
    reasons.first().copied()
}

/// Why the client would not decode the fallback conversion either (8-bit SDR H.264 High,
/// `width`×`height`, in HLS fMP4): its profiles do not name H.264, or limit its size or
/// profile. `None` when the conversion suits it.
pub(crate) fn h264_output_refusal(body: &Value, width: u32, height: u32) -> Option<&'static str> {
    let profile = field(body, "DeviceProfile")?;
    refusal(
        profile,
        &VideoFacts::h264_output(width, height),
        "mp4",
        &["DirectPlayProfiles", "TranscodingProfiles"],
    )
}

/// The Jellyfin name of an audio codec, with the other spellings clients and probes use.
fn canonical_audio_codec(codec: &str) -> String {
    let c = codec.trim().to_ascii_lowercase();
    match c.as_str() {
        "ec3" | "ec-3" => "eac3".to_owned(),
        "ac-3" => "ac3".to_owned(),
        "dca" => "dts".to_owned(),
        "true-hd" | "true_hd" => "truehd".to_owned(),
        _ => c,
    }
}

/// Why the client of a `PlaybackInfo` body would not play, as is, a Dolby Vision Profile 7
/// file that Direct Play rewrites on the fly to Profile 8.1 (`CAR-36`): `track` is its video,
/// stored in `container`, and `audio_codec` the sound the app will play. The video is checked
/// as `DOVIWithHDR10` (what the stream carries), and a video `DirectPlayProfiles` entry must
/// take the container, the video and the sound together. `None` when the app takes the file.
/// Stricter than [`video_refusal`]: an app that lists no video `DirectPlayProfiles` keeps the
/// HLS stream it played before, since nothing says it plays a file as is.
pub(crate) fn dv81_direct_play_refusal(
    body: &Value,
    track: &MediaTrack,
    container: &str,
    audio_codec: Option<&str>,
) -> Option<&'static str> {
    let Some(profile) = field(body, "DeviceProfile") else {
        return Some("ContainerNotSupported");
    };
    // Dolby Vision is 10-bit HDR: `Main 10` in HEVC, as in `VideoFacts::candidates`.
    let codec_name = canonical_codec(&track.codec);
    let facts = VideoFacts {
        profile: (codec_name == "hevc").then_some("main10"),
        codec: codec_name,
        width: track.width.map(i64::from),
        height: track.height.map(i64::from),
        bit_depth: Some(10),
        range: Some("doviwithhdr10"),
    };
    if let Some(reason) = refusal(profile, &facts, container, &["DirectPlayProfiles"]) {
        return Some(reason);
    }
    let entries: Vec<&Value> = array_field(profile, "DirectPlayProfiles")
        .iter()
        .filter(|e| is_video_entry(e))
        .collect();
    let containers = container_names(container);
    let codec = [facts.codec.as_str()];
    let audio = audio_codec.map(canonical_audio_codec);
    let takes_file = |entry: &&Value| {
        (containers.is_empty()
            || list_allows(str_field(entry, "Container"), containers, |c| {
                c.to_ascii_lowercase()
            }))
            && list_allows(str_field(entry, "VideoCodec"), &codec, canonical_codec)
            && audio.as_deref().is_none_or(|a| {
                list_allows(str_field(entry, "AudioCodec"), &[a], canonical_audio_codec)
            })
    };
    if entries.iter().any(takes_file) {
        None
    } else if audio.is_some()
        && entries.iter().any(|e| {
            list_allows(str_field(e, "Container"), containers, |c| {
                c.to_ascii_lowercase()
            }) && list_allows(str_field(e, "VideoCodec"), &codec, canonical_codec)
        })
    {
        Some("AudioCodecNotSupported")
    } else {
        Some("ContainerNotSupported")
    }
}

/// The first rule of `profile` that `facts` breaks: its codec in none of the video entries of
/// `codec_lists` (when there are any), or a condition of an applying `CodecProfiles` entry.
fn refusal(
    profile: &Value,
    facts: &VideoFacts,
    container: &str,
    codec_lists: &[&str],
) -> Option<&'static str> {
    let codec = [facts.codec.as_str()];
    let entries: Vec<&Value> = codec_lists
        .iter()
        .flat_map(|list| array_field(profile, list))
        .filter(|e| is_video_entry(e))
        .collect();
    if entries.is_empty() {
        return None;
    }
    if !entries
        .iter()
        .any(|e| list_allows(str_field(e, "VideoCodec"), &codec, canonical_codec))
    {
        return Some("VideoCodecNotSupported");
    }

    let containers = container_names(container);
    for codec_profile in array_field(profile, "CodecProfiles") {
        let applies = is_video_entry(codec_profile)
            && list_allows(str_field(codec_profile, "Codec"), &codec, canonical_codec)
            && (containers.is_empty()
                || list_allows(str_field(codec_profile, "Container"), containers, |c| {
                    c.to_ascii_lowercase()
                }))
            && array_field(codec_profile, "ApplyConditions")
                .iter()
                .all(|c| broken_property(c, facts).is_none());
        if !applies {
            continue;
        }
        if let Some(broken) = array_field(codec_profile, "Conditions")
            .iter()
            .find_map(|c| broken_property(c, facts))
        {
            return Some(broken.reason());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use caramel_core::TrackKind;
    use serde_json::json;
    use uuid::Uuid;

    fn video(codec: &str, height: i32, hdr: Option<HdrFormat>) -> MediaTrack {
        MediaTrack {
            id: Uuid::nil(),
            media_file_id: Uuid::nil(),
            stream_index: 0,
            kind: TrackKind::Video,
            codec: codec.to_owned(),
            language: None,
            title: None,
            is_default: true,
            is_forced: false,
            width: Some(height * 16 / 9),
            height: Some(height),
            hdr_format: hdr,
            dv_profile: None,
            channels: None,
            bitrate_bps: None,
            atmos: false,
            external_path: None,
        }
    }

    fn body(direct_play: Value, codec_profiles: Value) -> Value {
        json!({ "DeviceProfile": {
            "DirectPlayProfiles": direct_play,
            "CodecProfiles": codec_profiles,
        }})
    }

    /// The shape Jellyfin for Android TV sends (`deviceProfile.kt`): every codec in
    /// `DirectPlayProfiles`, the ones the device lacks refused with `VideoProfile equals none`.
    fn android_tv(supports_hevc: bool, supports_main10: bool, max_hevc_height: i32) -> Value {
        let hevc_profile = if supports_hevc {
            json!({ "Condition": "EqualsAny", "Property": "VideoProfile",
                    "Value": if supports_main10 { "main|main 10" } else { "main" } })
        } else {
            json!({ "Condition": "Equals", "Property": "VideoProfile", "Value": "none" })
        };
        body(
            json!([{ "Type": "Video", "Container": "mkv,mp4,webm",
                     "VideoCodec": "av1,h264,hevc,mpeg,mpeg2video,vc1,vp8,vp9" }]),
            json!([
                { "Type": "Video", "Codec": "hevc", "Conditions": [hevc_profile] },
                { "Type": "Video", "Codec": "hevc", "Conditions": [
                    { "Condition": "LessThanEqual", "Property": "VideoLevel", "Value": "153" }],
                  "ApplyConditions": [
                    { "Condition": "Equals", "Property": "VideoProfile", "Value": "main" }] },
                { "Type": "Video", "Codec": "hevc", "Conditions": [
                    { "Condition": "LessThanEqual", "Property": "Width",
                      "Value": (max_hevc_height * 16 / 9).to_string() },
                    { "Condition": "LessThanEqual", "Property": "Height",
                      "Value": max_hevc_height.to_string() }] },
                { "Type": "Video", "Codec": "hevc", "Conditions": [
                    { "Condition": "NotEquals", "Property": "VideoRangeType",
                      "Value": "DOVIInvalid|DOVI|HDR10Plus" }],
                  "ApplyConditions": [
                    { "Condition": "EqualsAny", "Property": "VideoRangeType",
                      "Value": "DOVIInvalid|DOVI|HDR10Plus" }] },
            ]),
        )
    }

    #[test]
    fn no_device_profile_or_no_video_direct_play_keeps_the_file() {
        let hevc = video("hevc", 1080, None);
        assert_eq!(video_refusal(&Value::Null, &hevc, "mkv"), None);
        assert_eq!(video_refusal(&json!({}), &hevc, "mkv"), None);
        let audio_only = body(json!([{ "Type": "Audio", "AudioCodec": "aac" }]), json!([]));
        assert_eq!(video_refusal(&audio_only, &hevc, "mkv"), None);
    }

    #[test]
    fn a_codec_missing_from_direct_play_is_refused() {
        let profile = body(
            json!([{ "Type": "Video", "Container": "mp4,mkv", "VideoCodec": "h264,h265" }]),
            json!([]),
        );
        assert_eq!(
            video_refusal(&profile, &video("h264", 1080, None), "mkv"),
            None
        );
        // `h265` in the profile is the same codec as `hevc` from the probe.
        assert_eq!(
            video_refusal(&profile, &video("hevc", 1080, None), "mkv"),
            None
        );
        for codec in ["av1", "vp9", "mpeg2video"] {
            assert_eq!(
                video_refusal(&profile, &video(codec, 1080, None), "mkv"),
                Some("VideoCodecNotSupported"),
                "{codec}"
            );
        }
        let unrestricted = body(json!([{ "Type": "Video", "Container": "mkv" }]), json!([]));
        assert_eq!(
            video_refusal(&unrestricted, &video("av1", 1080, None), "mkv"),
            None
        );
    }

    #[test]
    fn android_tv_without_hevc_gets_hevc_converted() {
        let no_hevc = android_tv(false, false, 2160);
        assert_eq!(
            video_refusal(&no_hevc, &video("hevc", 1080, None), "mkv"),
            Some("VideoProfileNotSupported")
        );
        assert_eq!(
            video_refusal(&no_hevc, &video("h264", 1080, None), "mkv"),
            None
        );
        let hevc = android_tv(true, true, 2160);
        assert_eq!(
            video_refusal(&hevc, &video("hevc", 2160, None), "mkv"),
            None
        );
        assert_eq!(
            video_refusal(&hevc, &video("hevc", 2160, Some(HdrFormat::Hdr10)), "mkv"),
            None
        );
    }

    #[test]
    fn android_tv_without_main_10_gets_hdr_hevc_converted() {
        let main_only = android_tv(true, false, 2160);
        assert_eq!(
            video_refusal(
                &main_only,
                &video("hevc", 1080, Some(HdrFormat::Hdr10)),
                "mkv"
            ),
            Some("VideoProfileNotSupported")
        );
        // An SDR HEVC track may be Main or Main 10: Caramel does not know, so it is sent.
        assert_eq!(
            video_refusal(&main_only, &video("hevc", 1080, None), "mkv"),
            None
        );
    }

    #[test]
    fn a_picture_bigger_than_the_decoder_is_refused() {
        let hd_tv = android_tv(true, true, 1080);
        assert_eq!(
            video_refusal(&hd_tv, &video("hevc", 2160, None), "mkv"),
            Some("VideoResolutionNotSupported")
        );
        assert_eq!(
            video_refusal(&hd_tv, &video("hevc", 1080, None), "mkv"),
            None
        );
    }

    #[test]
    fn hdr10_plus_falls_back_to_hdr10_and_dolby_vision_is_left_alone() {
        let tv = android_tv(true, true, 2160);
        // HDR10+ is refused by name but plays as HDR10.
        assert_eq!(
            video_refusal(&tv, &video("hevc", 2160, Some(HdrFormat::Hdr10Plus)), "mkv"),
            None
        );
        let sdr_only = body(
            json!([{ "Type": "Video", "VideoCodec": "hevc,h264" }]),
            json!([{ "Type": "Video", "Codec": "hevc", "Conditions": [
                { "Condition": "EqualsAny", "Property": "VideoRangeType", "Value": "SDR" }] }]),
        );
        assert_eq!(
            video_refusal(
                &sdr_only,
                &video("hevc", 1080, Some(HdrFormat::Hdr10)),
                "mkv"
            ),
            Some("VideoRangeTypeNotSupported")
        );
        assert_eq!(
            video_refusal(&sdr_only, &video("hevc", 1080, None), "mkv"),
            None
        );
        // Dolby Vision ranges are decided by `PlaybackInfo` itself (P7 → 8.1, HDR10 fallback…).
        let mut dv = video("hevc", 2160, Some(HdrFormat::DolbyVision));
        dv.dv_profile = Some(8);
        assert_eq!(video_refusal(&sdr_only, &dv, "mkv"), None);
        assert_eq!(video_refusal(&tv, &dv, "mkv"), None);
    }

    #[test]
    fn codec_profiles_follow_their_codec_and_container() {
        let profile = body(
            json!([{ "Type": "Video", "VideoCodec": "hevc,h264" }]),
            json!([
                { "Type": "Video", "Codec": "h264", "Conditions": [
                    { "Condition": "LessThanEqual", "Property": "VideoBitDepth", "Value": "8" }] },
                { "Type": "Video", "Codec": "hevc", "Container": "mp4", "Conditions": [
                    { "Condition": "LessThanEqual", "Property": "Height", "Value": "720" }] },
            ]),
        );
        assert_eq!(
            video_refusal(
                &profile,
                &video("h264", 1080, Some(HdrFormat::Hdr10)),
                "mkv"
            ),
            Some("VideoBitDepthNotSupported")
        );
        assert_eq!(
            video_refusal(&profile, &video("hevc", 1080, None), "mkv"),
            None
        );
        assert_eq!(
            video_refusal(&profile, &video("hevc", 1080, None), "mp4"),
            Some("VideoResolutionNotSupported")
        );
    }

    #[test]
    fn unknown_values_and_properties_pass() {
        let profile = body(
            json!([{ "Type": "Video", "VideoCodec": "h264" }]),
            json!([{ "Type": "Video", "Codec": "h264", "Conditions": [
                { "Condition": "LessThanEqual", "Property": "VideoLevel", "Value": "41" },
                { "Condition": "LessThanEqual", "Property": "RefFrames", "Value": "4" },
                { "Condition": "EqualsAny", "Property": "VideoProfile", "Value": "high|main" },
                { "Condition": "LessThanEqual", "Property": "VideoBitDepth", "Value": "8" }] }]),
        );
        assert_eq!(
            video_refusal(&profile, &video("h264", 1080, None), "mkv"),
            None
        );
    }

    #[test]
    fn an_hdr10_plus_track_needs_one_range_that_passes_every_condition() {
        // Split in two conditions, HDR10+ and its HDR10 fallback are both refused.
        let split = body(
            json!([{ "Type": "Video", "VideoCodec": "hevc" }]),
            json!([{ "Type": "Video", "Codec": "hevc", "Conditions": [
                { "Condition": "NotEquals", "Property": "VideoRangeType", "Value": "HDR10Plus" },
                { "Condition": "NotEquals", "Property": "VideoRangeType", "Value": "HDR10" }] }]),
        );
        assert_eq!(
            video_refusal(
                &split,
                &video("hevc", 1080, Some(HdrFormat::Hdr10Plus)),
                "mkv"
            ),
            Some("VideoRangeTypeNotSupported")
        );
    }

    #[test]
    fn the_h264_output_must_suit_the_client_too() {
        assert_eq!(h264_output_refusal(&json!({}), 1280, 720), None);
        let tv = android_tv(false, false, 2160);
        assert_eq!(h264_output_refusal(&tv, 1280, 720), None);
        let small = body(
            json!([{ "Type": "Video", "VideoCodec": "h264" }]),
            json!([{ "Type": "Video", "Codec": "h264", "Conditions": [
                { "Condition": "LessThanEqual", "Property": "Height", "Value": "480" }] }]),
        );
        assert_eq!(
            h264_output_refusal(&small, 1280, 720),
            Some("VideoResolutionNotSupported")
        );
        assert_eq!(h264_output_refusal(&small, 854, 480), None);
        let baseline_only = body(
            json!([{ "Type": "Video", "VideoCodec": "h264" }]),
            json!([{ "Type": "Video", "Codec": "h264", "Conditions": [
                { "Condition": "EqualsAny", "Property": "VideoProfile",
                  "Value": "baseline|constrained baseline" }] }]),
        );
        assert_eq!(
            h264_output_refusal(&baseline_only, 854, 480),
            Some("VideoProfileNotSupported")
        );
        // H.264 named only among the transcoding profiles is enough for the HLS output.
        let transcode_only = json!({ "DeviceProfile": {
            "DirectPlayProfiles": [{ "Type": "Video", "VideoCodec": "hevc" }],
            "TranscodingProfiles": [{ "Type": "Video", "Protocol": "hls", "VideoCodec": "h264" }],
        }});
        assert_eq!(h264_output_refusal(&transcode_only, 1280, 720), None);
        let no_h264 = body(
            json!([{ "Type": "Video", "VideoCodec": "hevc" }]),
            json!([]),
        );
        assert_eq!(
            h264_output_refusal(&no_h264, 1280, 720),
            Some("VideoCodecNotSupported")
        );
    }

    #[test]
    fn a_profile_7_file_played_directly_needs_the_container_video_and_sound() {
        let dv = video("hevc", 2160, Some(HdrFormat::DolbyVision));
        let profile = |container: &str, audio: &str| {
            json!({ "DeviceProfile": {
                "DirectPlayProfiles": [{
                    "Type": "Video", "Container": container,
                    "VideoCodec": "h264,hevc", "AudioCodec": audio
                }],
                "CodecProfiles": [{
                    "Type": "Video", "Codec": "hevc",
                    "Conditions": [{ "Condition": "NotEquals", "Property": "VideoRangeType",
                        "Value": "DOVIWithEL|DOVIWithELHDR10Plus" }]
                }]
            }})
        };
        let ok = profile("mkv,mp4", "ac3,truehd");
        assert_eq!(
            dv81_direct_play_refusal(&ok, &dv, "mkv", Some("truehd")),
            None
        );
        // Another spelling of the same codec.
        assert_eq!(
            dv81_direct_play_refusal(&profile("mkv", "eac3"), &dv, "mkv", Some("ec3")),
            None
        );
        assert_eq!(
            dv81_direct_play_refusal(&profile("mkv", "ac3"), &dv, "mkv", Some("truehd")),
            Some("AudioCodecNotSupported")
        );
        assert_eq!(
            dv81_direct_play_refusal(&profile("mp4", "truehd"), &dv, "mkv", Some("truehd")),
            Some("ContainerNotSupported")
        );
        // Profile 8.1 refused as well.
        let mut no_dv = ok;
        no_dv["DeviceProfile"]["CodecProfiles"][0]["Conditions"][0]["Value"] =
            json!("DOVIWithEL|DOVIWithHDR10");
        assert_eq!(
            dv81_direct_play_refusal(&no_dv, &dv, "mkv", Some("truehd")),
            Some("VideoRangeTypeNotSupported")
        );
        // Nothing says the app plays a file as is: it keeps the HLS stream.
        let no_list = json!({ "DeviceProfile": { "CodecProfiles": [] } });
        assert!(dv81_direct_play_refusal(&no_list, &dv, "mkv", Some("truehd")).is_some());
        assert!(dv81_direct_play_refusal(&json!({}), &dv, "mkv", Some("truehd")).is_some());
    }
}
