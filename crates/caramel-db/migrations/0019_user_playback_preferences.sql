-- Per-account playback preferences of Settings › Playback and Subtitles & Audio (CAR-313).
-- On by default, as the switches showed before they were kept.
ALTER TABLE users ADD COLUMN prefer_direct_play INTEGER NOT NULL DEFAULT 1;
ALTER TABLE users ADD COLUMN prefer_original_audio INTEGER NOT NULL DEFAULT 1;
ALTER TABLE users ADD COLUMN auto_subtitles INTEGER NOT NULL DEFAULT 1;
