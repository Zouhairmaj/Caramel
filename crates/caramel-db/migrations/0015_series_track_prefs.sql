-- Audio and subtitle language chosen last in a series, per account (CAR-111): the next
-- episode starts with them, in the web player and in Jellyfin apps (PlaybackInfo).
--
-- Languages, not track ids: track ids differ from one episode file to the next.
-- `subtitle_language` NULL with `subtitles_off` = 1 means "subtitles off".
CREATE TABLE series_track_prefs (
    user_id           TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    series_id         TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    audio_language    TEXT,
    subtitle_language TEXT,
    subtitles_off     INTEGER NOT NULL DEFAULT 0,
    updated_at        TEXT NOT NULL,
    PRIMARY KEY (user_id, series_id)
) WITHOUT ROWID;
