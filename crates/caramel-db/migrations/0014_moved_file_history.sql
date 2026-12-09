-- Keep what each account did with a title when its file is moved or renamed (CAR-129).
--
-- When a file of a movie or episode vanishes from disk, the scan writes down the
-- file's fingerprint (exact size + container + kind) with the progress and collections
-- of its title, just before the title is pruned. When a file with the same fingerprint
-- is (or already was) indexed under another title, in any library, the scan copies them
-- over and forgets the note. Notes that never find their file are dropped after 30 days.

CREATE TABLE vanished_files (
    id             INTEGER PRIMARY KEY,
    source_item_id TEXT NOT NULL,
    kind           TEXT NOT NULL CHECK (kind IN ('movie', 'episode')),
    size_bytes     INTEGER NOT NULL,
    container      TEXT NOT NULL,
    vanished_at    TEXT NOT NULL
);

CREATE TABLE vanished_watch_progress (
    vanished_file_id INTEGER NOT NULL REFERENCES vanished_files(id) ON DELETE CASCADE,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    position_seconds INTEGER NOT NULL,
    duration_seconds INTEGER NOT NULL,
    completed        INTEGER NOT NULL,
    last_watched_at  TEXT NOT NULL,
    PRIMARY KEY (vanished_file_id, user_id)
) WITHOUT ROWID;

CREATE TABLE vanished_collection_items (
    vanished_file_id INTEGER NOT NULL REFERENCES vanished_files(id) ON DELETE CASCADE,
    collection_id    TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,
    added_at         TEXT NOT NULL,
    PRIMARY KEY (vanished_file_id, collection_id)
) WITHOUT ROWID;

-- Progress of one title, for every account: read when a file vanishes (and by the cascade
-- that deletes a pruned title's progress). The primary key starts with user_id.
CREATE INDEX idx_watch_progress_media_item ON watch_progress (media_item_id);
