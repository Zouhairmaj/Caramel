-- Subtitle files stored next to a video (`Movie.en.srt`, `Subs/English.srt`) are listed as
-- subtitle tracks of that video. `external_path` is the subtitle file's path; NULL for every
-- stream that lives inside the video container.
ALTER TABLE media_tracks ADD COLUMN external_path TEXT;
