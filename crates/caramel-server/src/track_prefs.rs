//! Audio and subtitle languages remembered per series and per account (CAR-111).
//!
//! When someone picks a French audio track and English subtitles in an episode, the next
//! episodes of that series start with French audio and English subtitles, in the web player
//! and in Jellyfin apps (`PlaybackInfo`). Languages are stored, not track ids: each episode
//! is its own file with its own tracks.

use caramel_core::{MediaItem, MediaKind, MediaTrack, TrackKind};
use caramel_db::SeriesTrackPrefs;
use uuid::Uuid;

use crate::error::ApiResult;
use crate::state::AppState;

/// A language worth remembering: a code that is not empty and not "undetermined".
#[must_use]
pub fn known_language(code: Option<&str>) -> Option<String> {
    let code = code?.trim().to_ascii_lowercase();
    (!code.is_empty() && code != "und" && code != "unknown").then_some(code)
}

/// The same language written two ways (`fre` / `fra` / `fr`): Caramel stores the code a file
/// carries, and files disagree.
#[must_use]
pub fn same_language(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_ascii_lowercase(), b.trim().to_ascii_lowercase());
    a == b
        || crate::jellyfin::language_name(&a)
            .zip(crate::jellyfin::language_name(&b))
            .is_some_and(|(x, y)| x == y)
}

fn matches(track: &MediaTrack, language: &str) -> bool {
    track
        .language
        .as_deref()
        .is_some_and(|l| same_language(l, language))
}

/// The audio track of one file in the remembered language: the default one among them,
/// else the first. `None` when nothing is remembered or no track has that language.
#[must_use]
pub fn audio_track<'a>(
    file_id: Uuid,
    tracks: &'a [MediaTrack],
    prefs: &SeriesTrackPrefs,
) -> Option<&'a MediaTrack> {
    let language = prefs.audio_language.as_deref()?;
    let mut found: Vec<&MediaTrack> = tracks
        .iter()
        .filter(|t| {
            t.media_file_id == file_id && t.kind == TrackKind::Audio && matches(t, language)
        })
        .collect();
    found.sort_by_key(|t| t.stream_index);
    found
        .iter()
        .find(|t| t.is_default)
        .or_else(|| found.first())
        .copied()
}

/// Subtitles to start with in one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleChoice<'a> {
    /// Nothing remembered (or no track in that language): keep the file's own default.
    Keep,
    /// Subtitles were turned off: only a forced track (foreign lines), if the file has one.
    Off(Option<&'a MediaTrack>),
    /// A track in the remembered language (a full one rather than a forced one).
    Track(&'a MediaTrack),
}

/// See [`SubtitleChoice`].
#[must_use]
pub fn subtitle_choice<'a>(
    file_id: Uuid,
    tracks: &'a [MediaTrack],
    prefs: &SeriesTrackPrefs,
) -> SubtitleChoice<'a> {
    let mut subs: Vec<&MediaTrack> = tracks
        .iter()
        .filter(|t| t.media_file_id == file_id && t.kind == TrackKind::Subtitle)
        .collect();
    subs.sort_by_key(|t| t.stream_index);
    if prefs.subtitles_off {
        // Forced subtitles translate foreign lines of the dialogue: keep the ones in the
        // language the episode will be heard in (remembered, else the file's default audio).
        let heard = prefs.audio_language.clone().or_else(|| {
            tracks
                .iter()
                .filter(|t| t.media_file_id == file_id && t.kind == TrackKind::Audio)
                .min_by_key(|t| (!t.is_default, t.stream_index))
                .and_then(|t| known_language(t.language.as_deref()))
        });
        let forced = subs.iter().copied().find(|t| {
            t.is_forced
                && match (&heard, known_language(t.language.as_deref())) {
                    (Some(heard), Some(lang)) => same_language(heard, &lang),
                    _ => true,
                }
        });
        return SubtitleChoice::Off(forced);
    }
    let Some(language) = prefs.subtitle_language.as_deref() else {
        return SubtitleChoice::Keep;
    };
    let in_language: Vec<&MediaTrack> = subs
        .iter()
        .copied()
        .filter(|t| matches(t, language))
        .collect();
    in_language
        .iter()
        .find(|t| !t.is_forced && t.is_default)
        .or_else(|| in_language.iter().find(|t| !t.is_forced))
        .or_else(|| in_language.first())
        .map_or(SubtitleChoice::Keep, |t| SubtitleChoice::Track(t))
}

/// What `user_id` chose last in the series of `item` (episodes only).
pub async fn prefs_for(
    state: &AppState,
    user_id: Uuid,
    item: &MediaItem,
) -> ApiResult<Option<SeriesTrackPrefs>> {
    if item.kind != MediaKind::Episode {
        return Ok(None);
    }
    let Some(series) = state.db.series_of(item.id).await? else {
        return Ok(None);
    };
    Ok(state.db.get_series_track_prefs(user_id, series).await?)
}

/// Remember the tracks just chosen in an episode for the rest of its series. `audio`:
/// the audio track playing, if known. `subtitle`: `None` when the client did not say,
/// `Some(None)` for subtitles off, `Some(Some(track))` for a subtitle track.
pub async fn remember(
    state: &AppState,
    user_id: Uuid,
    item: &MediaItem,
    audio: Option<&MediaTrack>,
    subtitle: Option<Option<&MediaTrack>>,
) -> ApiResult<()> {
    if item.kind != MediaKind::Episode {
        return Ok(());
    }
    let audio_language = audio.and_then(|t| known_language(t.language.as_deref()));
    let (subtitle_language, subtitles_off, said_subtitles) = match subtitle {
        None => (None, false, false),
        Some(None) => (None, true, true),
        // A forced track is shown by itself, it says nothing about wanting subtitles.
        Some(Some(t)) if t.is_forced => (None, false, false),
        Some(Some(t)) => (known_language(t.language.as_deref()), false, true),
    };
    if audio_language.is_none() && !said_subtitles {
        return Ok(());
    }
    let Some(series) = state.db.series_of(item.id).await? else {
        return Ok(());
    };
    let mut prefs = SeriesTrackPrefs {
        audio_language,
        subtitle_language,
        subtitles_off,
    };
    if !said_subtitles {
        // Keep whatever was said about subtitles before.
        if let Some(stored) = state.db.get_series_track_prefs(user_id, series).await? {
            prefs.subtitles_off = stored.subtitles_off;
        }
    }
    state
        .db
        .save_series_track_prefs(user_id, series, &prefs)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(file: Uuid, index: i32, kind: TrackKind, lang: Option<&str>) -> MediaTrack {
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: file,
            stream_index: index,
            kind,
            codec: "aac".to_owned(),
            language: lang.map(str::to_owned),
            title: None,
            is_default: false,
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
    fn languages_match_across_codes() {
        assert!(same_language("fre", "fra"));
        assert!(same_language("fr", "FRE"));
        assert!(same_language("eng", "en"));
        assert!(!same_language("eng", "fre"));
        assert_eq!(known_language(Some("und")), None);
        assert_eq!(known_language(Some(" FRE ")), Some("fre".to_owned()));
    }

    #[test]
    fn picks_the_remembered_audio_and_subtitles() {
        let file = Uuid::new_v4();
        let mut en = track(file, 1, TrackKind::Audio, Some("eng"));
        en.is_default = true;
        let fr = track(file, 2, TrackKind::Audio, Some("fra"));
        let mut forced = track(file, 3, TrackKind::Subtitle, Some("fre"));
        forced.is_forced = true;
        let full = track(file, 4, TrackKind::Subtitle, Some("fre"));
        let tracks = vec![en, fr.clone(), forced.clone(), full.clone()];

        let prefs = SeriesTrackPrefs {
            audio_language: Some("fre".to_owned()),
            subtitle_language: Some("fr".to_owned()),
            subtitles_off: false,
        };
        assert_eq!(
            audio_track(file, &tracks, &prefs).map(|t| t.id),
            Some(fr.id)
        );
        assert_eq!(
            subtitle_choice(file, &tracks, &prefs),
            SubtitleChoice::Track(&tracks[3])
        );

        let off = SeriesTrackPrefs {
            subtitles_off: true,
            ..SeriesTrackPrefs::default()
        };
        assert_eq!(audio_track(file, &tracks, &off), None);
        // Heard in English (the default audio): the forced French track is not wanted.
        assert_eq!(
            subtitle_choice(file, &tracks, &off),
            SubtitleChoice::Off(None)
        );
        // Heard in French: its forced track stays on.
        let off_french = SeriesTrackPrefs {
            audio_language: Some("fra".to_owned()),
            subtitles_off: true,
            ..SeriesTrackPrefs::default()
        };
        assert_eq!(
            subtitle_choice(file, &tracks, &off_french),
            SubtitleChoice::Off(Some(&tracks[2]))
        );

        let other = SeriesTrackPrefs {
            subtitle_language: Some("ger".to_owned()),
            ..SeriesTrackPrefs::default()
        };
        assert_eq!(subtitle_choice(file, &tracks, &other), SubtitleChoice::Keep);
    }
}
