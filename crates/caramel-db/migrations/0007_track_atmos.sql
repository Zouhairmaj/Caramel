-- Dolby Atmos flag per audio track (E-AC-3 JOC or TrueHD Atmos), read from the first frames.
ALTER TABLE media_tracks ADD COLUMN atmos INTEGER NOT NULL DEFAULT 0;

-- Files scanned before this version were never checked for Dolby Atmos or HDR10+.
-- The scanner re-probes a file when its stored modification time differs from the one on
-- disk: reset it so the next scan reads every file again (items and metadata are kept).
UPDATE media_files SET modified_at = '1970-01-01T00:00:00.000000Z';
