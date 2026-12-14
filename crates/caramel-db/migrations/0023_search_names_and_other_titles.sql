-- Search finds titles by cast and crew names, by genre and by their other titles (CAR-349).
--
-- FTS5 cannot add a column to an existing index, so the index is built again with three
-- more columns, filled from the tables that hold them:
--   people      names of directors, creators and actors (`media_credits`);
--   genres      genre names (`media_genres`);
--   alt_titles  other titles of the film or series from TMDB, in other countries and
--               languages (`media_items.alt_titles`, one per line).
-- `caramel-db` rebuilds a title's row when its credits or genres are replaced; the
-- triggers below keep it in step with the title's own texts.

ALTER TABLE media_items ADD COLUMN alt_titles TEXT;
-- 1 once TMDB has been asked for the other titles, even when it has none.
ALTER TABLE media_items ADD COLUMN alt_titles_synced INTEGER NOT NULL DEFAULT 0;

DROP TRIGGER IF EXISTS media_items_fts_ai;
DROP TRIGGER IF EXISTS media_items_fts_ad;
DROP TRIGGER IF EXISTS media_items_fts_au;
DROP TABLE IF EXISTS media_items_fts_vocab;
DROP TABLE IF EXISTS media_items_fts_map;
DROP TABLE IF EXISTS media_items_fts;

CREATE VIRTUAL TABLE media_items_fts USING fts5(
    media_item_id UNINDEXED,
    title,
    original_title,
    overview,
    tagline,
    people,
    genres,
    alt_titles,
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TABLE media_items_fts_map (
    media_item_id TEXT PRIMARY KEY NOT NULL,
    fts_rowid INTEGER NOT NULL
);

CREATE VIRTUAL TABLE media_items_fts_vocab USING fts5vocab(media_items_fts, 'col');

INSERT INTO media_items_fts(media_item_id, title, original_title, overview, tagline, people, genres, alt_titles)
SELECT
    m.id, m.title, m.original_title, m.overview, m.tagline,
    (SELECT group_concat(c.person_name, ' ') FROM media_credits c WHERE c.media_item_id = m.id),
    (SELECT group_concat(g.name, ' ') FROM media_genres g WHERE g.media_item_id = m.id),
    m.alt_titles
FROM media_items m;

INSERT INTO media_items_fts_map(media_item_id, fts_rowid)
SELECT media_item_id, rowid FROM media_items_fts;

CREATE TRIGGER media_items_fts_ai AFTER INSERT ON media_items BEGIN
    INSERT INTO media_items_fts(media_item_id, title, original_title, overview, tagline, people, genres, alt_titles)
    VALUES (
        new.id, new.title, new.original_title, new.overview, new.tagline,
        (SELECT group_concat(c.person_name, ' ') FROM media_credits c WHERE c.media_item_id = new.id),
        (SELECT group_concat(g.name, ' ') FROM media_genres g WHERE g.media_item_id = new.id),
        new.alt_titles
    );
    INSERT INTO media_items_fts_map(media_item_id, fts_rowid)
    VALUES (new.id, last_insert_rowid());
END;

CREATE TRIGGER media_items_fts_ad AFTER DELETE ON media_items BEGIN
    DELETE FROM media_items_fts
    WHERE rowid = (SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = old.id);
    DELETE FROM media_items_fts_map WHERE media_item_id = old.id;
END;

CREATE TRIGGER media_items_fts_au
AFTER UPDATE OF title, original_title, overview, tagline, alt_titles ON media_items BEGIN
    DELETE FROM media_items_fts
    WHERE rowid = (SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = old.id);
    DELETE FROM media_items_fts_map WHERE media_item_id = old.id;
    INSERT INTO media_items_fts(media_item_id, title, original_title, overview, tagline, people, genres, alt_titles)
    VALUES (
        new.id, new.title, new.original_title, new.overview, new.tagline,
        (SELECT group_concat(c.person_name, ' ') FROM media_credits c WHERE c.media_item_id = new.id),
        (SELECT group_concat(g.name, ' ') FROM media_genres g WHERE g.media_item_id = new.id),
        new.alt_titles
    );
    INSERT INTO media_items_fts_map(media_item_id, fts_rowid)
    VALUES (new.id, last_insert_rowid());
END;
