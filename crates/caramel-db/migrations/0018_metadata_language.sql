-- Language of the TMDB texts (title, overview, tagline) of a movie or series (Kroma idea 3).
-- NULL: fetched before the language setting existed, so in English (`en-US`). When the
-- server's language changes, the titles whose language differs get their texts again.
ALTER TABLE media_items ADD COLUMN metadata_language TEXT;
