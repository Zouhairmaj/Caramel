-- Original language of a movie or series (ISO 639-1, TMDB's `original_language`), read by the
-- web player when the account prefers the original sound (CAR-313). NULL: not matched on
-- TMDB, or enriched before it was stored (filled in at the next scan).
ALTER TABLE media_items ADD COLUMN original_language TEXT;
