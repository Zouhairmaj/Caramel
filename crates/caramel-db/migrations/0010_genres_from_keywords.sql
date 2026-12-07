-- Genres now use the TMDB keywords (CAR-95): the combined series genres keep only the half
-- the keywords back, and themes (Samurai, Superheroes…) are added. Look up the genres of
-- every movie and series once more; the background genre backfill does it at startup.
UPDATE media_items SET genres_synced = 0 WHERE kind IN ('movie', 'series');
