-- TMDB vote count behind `media_items.rating` (CAR-195): the hero and detail page show
-- « 8.2 on TMDB · 29.7K votes ». NULL when the rating came from a local .nfo (no count,
-- and not TMDB's score) or was fetched before this column existed; the next metadata
-- refresh fills it.
ALTER TABLE media_items ADD COLUMN rating_votes INTEGER;
