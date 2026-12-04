-- Caramel Media Server — Initial SQLite schema (WAL + FTS5)

CREATE TABLE libraries (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('movies', 'shows')),
    root_path TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE media_items (
    id TEXT PRIMARY KEY NOT NULL,
    library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    parent_id TEXT REFERENCES media_items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('movie', 'series', 'season', 'episode')),
    title TEXT NOT NULL,
    sort_title TEXT NOT NULL,
    original_title TEXT,
    year INTEGER,
    season_number INTEGER,
    episode_number INTEGER,
    overview TEXT,
    tagline TEXT,
    runtime_seconds INTEGER,
    rating REAL,
    tmdb_id INTEGER,
    imdb_id TEXT,
    poster_path TEXT,
    backdrop_path TEXT,
    added_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_media_items_library_id ON media_items (library_id);
CREATE INDEX idx_media_items_parent_id ON media_items (parent_id);
CREATE INDEX idx_media_items_added_at ON media_items (added_at DESC);
CREATE INDEX idx_media_items_kind_sort_title ON media_items (kind, sort_title);

CREATE TABLE media_files (
    id TEXT PRIMARY KEY NOT NULL,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    path TEXT NOT NULL UNIQUE,
    size_bytes INTEGER NOT NULL,
    container TEXT NOT NULL,
    duration_seconds REAL,
    bitrate_bps INTEGER,
    modified_at TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_media_files_media_item_id ON media_files (media_item_id);

CREATE TABLE media_tracks (
    id TEXT PRIMARY KEY NOT NULL,
    media_file_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    stream_index INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('video', 'audio', 'subtitle')),
    codec TEXT NOT NULL,
    language TEXT,
    title TEXT,
    is_default INTEGER NOT NULL DEFAULT 0,
    is_forced INTEGER NOT NULL DEFAULT 0,
    width INTEGER,
    height INTEGER,
    hdr_format TEXT CHECK (hdr_format IS NULL OR hdr_format IN ('sdr', 'hdr10', 'hdr10_plus', 'dolby_vision', 'hlg')),
    dv_profile INTEGER,
    channels INTEGER,
    bitrate_bps INTEGER,
    UNIQUE (media_file_id, stream_index)
);

CREATE INDEX idx_media_tracks_media_file_id ON media_tracks (media_file_id);

CREATE TABLE collections (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    overview TEXT,
    poster_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE collection_items (
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL DEFAULT 0,
    added_at TEXT NOT NULL,
    PRIMARY KEY (collection_id, media_item_id)
);

CREATE TABLE media_credits (
    id TEXT PRIMARY KEY NOT NULL,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    person_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('director', 'creator', 'actor')),
    character_name TEXT,
    profile_path TEXT,
    display_order INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_media_credits_media_item_order ON media_credits (media_item_id, role, display_order);

CREATE TABLE users (
    id TEXT PRIMARY KEY NOT NULL,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE watch_progress (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position_seconds INTEGER NOT NULL DEFAULT 0,
    duration_seconds INTEGER NOT NULL DEFAULT 0,
    completed INTEGER NOT NULL DEFAULT 0,
    last_watched_at TEXT NOT NULL,
    PRIMARY KEY (user_id, media_item_id)
);

CREATE INDEX idx_watch_progress_continue ON watch_progress (user_id, completed, last_watched_at DESC);

-- Full-text search index over media_items kept in sync via triggers
CREATE VIRTUAL TABLE media_items_fts USING fts5(
    title,
    original_title,
    overview,
    tagline,
    content='media_items',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER media_items_fts_ai AFTER INSERT ON media_items BEGIN
    INSERT INTO media_items_fts(rowid, title, original_title, overview, tagline)
    VALUES (new.rowid, new.title, new.original_title, new.overview, new.tagline);
END;

CREATE TRIGGER media_items_fts_ad AFTER DELETE ON media_items BEGIN
    INSERT INTO media_items_fts(media_items_fts, rowid, title, original_title, overview, tagline)
    VALUES ('delete', old.rowid, old.title, old.original_title, old.overview, old.tagline);
END;

CREATE TRIGGER media_items_fts_au AFTER UPDATE ON media_items BEGIN
    INSERT INTO media_items_fts(media_items_fts, rowid, title, original_title, overview, tagline)
    VALUES ('delete', old.rowid, old.title, old.original_title, old.overview, old.tagline);
    INSERT INTO media_items_fts(rowid, title, original_title, overview, tagline)
    VALUES (new.rowid, new.title, new.original_title, new.overview, new.tagline);
END;
