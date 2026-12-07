-- Indexed lookup table for O(log N) FTS5 updates/deletes on media_items.
--
-- media_items_fts.media_item_id is UNINDEXED, so deleting by media_item_id
-- scanned the entire FTS5 table on every UPDATE or DELETE (O(N^2) during scans
-- and metadata enrichment). Mapping media_item_id -> fts_rowid lets triggers
-- delete by FTS5 rowid in O(log N), and restricting the UPDATE trigger to the
-- indexed text columns avoids FTS5 churn on non-text metadata updates.
--
-- SQLite FTS5 stores rowid as an explicit INTEGER PRIMARY KEY in its shadow
-- `_content` table, so VACUUM preserves FTS5 rowids and keeps this map valid.

CREATE TABLE media_items_fts_map (
    media_item_id TEXT PRIMARY KEY NOT NULL,
    fts_rowid INTEGER NOT NULL
);

INSERT OR REPLACE INTO media_items_fts_map(media_item_id, fts_rowid)
SELECT media_item_id, rowid FROM media_items_fts;

DROP TRIGGER IF EXISTS media_items_fts_ai;
DROP TRIGGER IF EXISTS media_items_fts_ad;
DROP TRIGGER IF EXISTS media_items_fts_au;

CREATE TRIGGER media_items_fts_ai AFTER INSERT ON media_items BEGIN
    INSERT INTO media_items_fts(media_item_id, title, original_title, overview, tagline)
    VALUES (new.id, new.title, new.original_title, new.overview, new.tagline);
    INSERT INTO media_items_fts_map(media_item_id, fts_rowid)
    VALUES (new.id, last_insert_rowid());
END;

CREATE TRIGGER media_items_fts_ad AFTER DELETE ON media_items BEGIN
    DELETE FROM media_items_fts
    WHERE rowid = (SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = old.id);
    DELETE FROM media_items_fts_map WHERE media_item_id = old.id;
END;

CREATE TRIGGER media_items_fts_au
AFTER UPDATE OF title, original_title, overview, tagline ON media_items BEGIN
    DELETE FROM media_items_fts
    WHERE rowid = (SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = old.id);
    DELETE FROM media_items_fts_map WHERE media_item_id = old.id;
    INSERT INTO media_items_fts(media_item_id, title, original_title, overview, tagline)
    VALUES (new.id, new.title, new.original_title, new.overview, new.tagline);
    INSERT INTO media_items_fts_map(media_item_id, fts_rowid)
    VALUES (new.id, last_insert_rowid());
END;
