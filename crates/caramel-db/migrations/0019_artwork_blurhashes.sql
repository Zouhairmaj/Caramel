-- BlurHash of each cached picture (CAR-343): a short text the Jellyfin apps turn into a
-- blurred preview while the real poster loads. Keyed by the file name in the artwork cache
-- (`<media_id>_poster.jpg`…); `modified_ms` is the file's modification time when the hash
-- was computed, so a picture written again gets a new hash. Not part of the catalog
-- counters: a new hash changes no title.
CREATE TABLE artwork_blurhashes (
    file        TEXT PRIMARY KEY NOT NULL,
    modified_ms INTEGER NOT NULL,
    blurhash    TEXT NOT NULL
) WITHOUT ROWID;
