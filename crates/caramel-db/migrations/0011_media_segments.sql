-- Skippable segments (recap, intro, end credits, preview) cached per media file (CAR-26).
-- Built on first playback from the file's chapters, then completed from TheIntroDB.
-- `online_checked_at` (unix seconds) is NULL until TheIntroDB answered for this file;
-- `online_failed_at` is the last failed attempt, so an offline NAS does not retry on every play.
CREATE TABLE media_segments_cache (
    media_file_id TEXT PRIMARY KEY NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    file_mtime INTEGER NOT NULL,
    file_size INTEGER NOT NULL,
    segments_json TEXT NOT NULL,
    online_checked_at INTEGER,
    online_failed_at INTEGER
);
