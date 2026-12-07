//! Shared domain types, configuration, and error definitions for Caramel Media Server.

pub mod config;
pub mod error;
pub mod models;

pub use config::{CaramelConfig, DEFAULT_DB_FILENAME, DEFAULT_LISTEN_PORT, DEFAULT_LOG_LEVEL};
pub use error::{CaramelError, CaramelResult};
pub use models::{
    Collection, CreditRole, HdrFormat, Library, LibraryKind, MediaFile, MediaItem, MediaKind,
    MediaTrack, PersonCredit, TrackKind, User, UserRole, WatchProgress,
};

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
}
