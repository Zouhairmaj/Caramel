-- Indexes for the list pages and the episode queries, and change counters for the caches (CAR-166).
--
-- Each new index replaces an older one it makes redundant, so writes (scans) do not get
-- slower: same number of indexes on media_items and media_tracks as before.

-- Lists are sorted with `ORDER BY sort_title COLLATE NOCASE`: the old index sorted in binary
-- order, so SQLite sorted every list again in a temporary B-tree. With this one, a list of
-- one kind (the Movies and Series pages) comes out sorted; a list of several kinds is
-- still sorted afterwards.
DROP INDEX IF EXISTS idx_media_items_kind_sort_title;
CREATE INDEX idx_media_items_kind_sort_title
    ON media_items (kind, sort_title COLLATE NOCASE);

-- Seasons of a series and episodes of a season: `parent_id = ? AND kind = ?` in one seek.
-- Also serves every `parent_id = ?` lookup the old single-column index served.
DROP INDEX IF EXISTS idx_media_items_parent_id;
CREATE INDEX idx_media_items_parent_kind ON media_items (parent_id, kind);

-- The video track of a file without reading its audio and subtitle rows. The old
-- single-column index duplicated the `UNIQUE (media_file_id, stream_index)` one.
DROP INDEX IF EXISTS idx_media_tracks_media_file_id;
CREATE INDEX idx_media_tracks_file_kind ON media_tracks (media_file_id, kind);

-- Collections of a set of items: the primary key starts with collection_id, so
-- `media_item_id IN (...)` read the whole table.
CREATE INDEX idx_collection_items_media_item
    ON collection_items (media_item_id, collection_id);

-- Change counters: two numbers the server reads to know whether what it computed from the
-- catalog (card lists, the Jellyfin TV tree) can be served again. Triggers keep them, so
-- no write can forget to move them, and a rolled-back write does not move them either.
--   catalog  : libraries, titles, files, tracks, genres, credits, collections
--   progress : what each account watched
CREATE TABLE catalog_state (
    name    TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL
) WITHOUT ROWID;
INSERT INTO catalog_state (name, version) VALUES ('catalog', 1), ('progress', 1);

CREATE TRIGGER catalog_state_libraries_ai AFTER INSERT ON libraries
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_libraries_au AFTER UPDATE ON libraries
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_libraries_ad AFTER DELETE ON libraries
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_media_items_ai AFTER INSERT ON media_items
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_items_au AFTER UPDATE ON media_items
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_items_ad AFTER DELETE ON media_items
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_media_files_ai AFTER INSERT ON media_files
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_files_au AFTER UPDATE ON media_files
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_files_ad AFTER DELETE ON media_files
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_media_tracks_ai AFTER INSERT ON media_tracks
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_tracks_au AFTER UPDATE ON media_tracks
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_tracks_ad AFTER DELETE ON media_tracks
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_media_genres_ai AFTER INSERT ON media_genres
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_genres_au AFTER UPDATE ON media_genres
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_genres_ad AFTER DELETE ON media_genres
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_media_credits_ai AFTER INSERT ON media_credits
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_credits_au AFTER UPDATE ON media_credits
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_media_credits_ad AFTER DELETE ON media_credits
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_collections_ai AFTER INSERT ON collections
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_collections_au AFTER UPDATE ON collections
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_collections_ad AFTER DELETE ON collections
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_collection_items_ai AFTER INSERT ON collection_items
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_collection_items_au AFTER UPDATE ON collection_items
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;
CREATE TRIGGER catalog_state_collection_items_ad AFTER DELETE ON collection_items
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'catalog';
END;

CREATE TRIGGER catalog_state_watch_progress_ai AFTER INSERT ON watch_progress
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'progress';
END;
CREATE TRIGGER catalog_state_watch_progress_au AFTER UPDATE ON watch_progress
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'progress';
END;
CREATE TRIGGER catalog_state_watch_progress_ad AFTER DELETE ON watch_progress
BEGIN
    UPDATE catalog_state SET version = version + 1 WHERE name = 'progress';
END;
