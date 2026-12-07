-- Genres of movies and series, under the names shared by both (TMDB movie genres, plus the
-- series-only ones: Kids, News, Reality, Soap, Talk). Filled from a local `.nfo` or TMDB.
CREATE TABLE media_genres (
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    name TEXT NOT NULL COLLATE NOCASE,
    display_order INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (media_item_id, name)
);

CREATE INDEX idx_media_genres_name ON media_genres (name);

-- 1 once the genres of a title have been looked up (even when it has none), so libraries
-- enriched before genres were stored get theirs once, without looking them up on every scan.
ALTER TABLE media_items ADD COLUMN genres_synced INTEGER NOT NULL DEFAULT 0;
