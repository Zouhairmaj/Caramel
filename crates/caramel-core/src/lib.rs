//! Shared domain types, configuration, and error definitions for Caramel Media Server.

pub mod config;
pub mod error;
pub mod io;
pub mod load_guard;
pub mod models;
pub mod segments;
pub mod text;

pub use config::{CaramelConfig, DEFAULT_DB_FILENAME, DEFAULT_LISTEN_PORT, DEFAULT_LOG_LEVEL};
pub use error::{CaramelError, CaramelResult};
pub use io::TrackedReader;
pub use models::{
    Collection, CreditRole, HdrFormat, Library, LibraryKind, MAX_CACHED_MKV_CUES, MediaFile,
    MediaItem, MediaKind, MediaTrack, MkvCuePoint, PersonCredit, TrackKind, User, UserPreferences,
    UserPreferencesPatch, UserRole, WatchProgress, decode_mkv_cues, encode_mkv_cues,
};
pub use segments::{
    ChapterMark, MediaSegment, SegmentKind, SegmentSource, merge_segments, segments_from_chapters,
};
pub use text::utf8_or_windows_1252;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credit_role_orders_directors_and_creators_first() {
        let mut roles = [CreditRole::Actor, CreditRole::Creator, CreditRole::Director];
        roles.sort();
        assert_eq!(
            roles,
            [CreditRole::Director, CreditRole::Creator, CreditRole::Actor]
        );
    }

    #[test]
    fn enum_roundtrip_str() {
        for kind in [LibraryKind::Movies, LibraryKind::Shows] {
            assert_eq!(kind.as_str().parse::<LibraryKind>().unwrap(), kind);
        }
        for kind in [
            MediaKind::Movie,
            MediaKind::Series,
            MediaKind::Season,
            MediaKind::Episode,
        ] {
            assert_eq!(kind.as_str().parse::<MediaKind>().unwrap(), kind);
        }
        for kind in [TrackKind::Video, TrackKind::Audio, TrackKind::Subtitle] {
            assert_eq!(kind.as_str().parse::<TrackKind>().unwrap(), kind);
        }
        for hdr in [
            HdrFormat::Sdr,
            HdrFormat::Hdr10,
            HdrFormat::Hdr10Plus,
            HdrFormat::DolbyVision,
            HdrFormat::Hlg,
        ] {
            assert_eq!(hdr.as_str().parse::<HdrFormat>().unwrap(), hdr);
        }
        for role in [CreditRole::Director, CreditRole::Creator, CreditRole::Actor] {
            assert_eq!(role.as_str().parse::<CreditRole>().unwrap(), role);
        }
        for role in [UserRole::Admin, UserRole::Member] {
            assert_eq!(role.as_str().parse::<UserRole>().unwrap(), role);
        }
    }

    #[test]
    fn mkv_cues_binary_codec_roundtrips_and_validates() {
        let cues = vec![
            MkvCuePoint {
                timestamp_ms: 0,
                cluster_offset: 4096,
            },
            MkvCuePoint {
                timestamp_ms: 4004,
                cluster_offset: 12_345_678,
            },
            MkvCuePoint {
                timestamp_ms: 7_200_000,
                cluster_offset: 80_000_000_000,
            },
        ];
        let encoded = encode_mkv_cues(&cues);
        assert_eq!(encoded.len(), cues.len() * 16);
        assert_eq!(decode_mkv_cues(&encoded), Some(cues));

        assert_eq!(decode_mkv_cues(&[]), None);
        assert_eq!(decode_mkv_cues(&[0u8; 15]), None);
        assert_eq!(decode_mkv_cues(&[0u8; 17]), None);
    }
}
