-- Subtitles looked for on their own when a new file has none in a wanted language (CAR-169):
-- one row per file and language already asked for, so a title nobody has subtitled is not
-- asked again at every scan, and one saved this way then deleted does not come back.
-- `lookups` counts those that asked every service.
CREATE TABLE auto_subtitle_lookups (
    media_file_id TEXT NOT NULL REFERENCES media_files (id) ON DELETE CASCADE,
    language TEXT NOT NULL,
    lookups INTEGER NOT NULL,
    last_lookup_at TEXT NOT NULL,
    saved INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (media_file_id, language)
) WITHOUT ROWID;
