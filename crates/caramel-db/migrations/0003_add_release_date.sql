-- Full release date (ISO `YYYY-MM-DD`): TMDB `release_date` (movies) / `first_air_date` (series),
-- or `<premiered>` / `<releasedate>` / `<aired>` from a local .nfo. Lets the catalog sort
-- titles of the same year chronologically instead of alphabetically.
ALTER TABLE media_items ADD COLUMN release_date TEXT;
