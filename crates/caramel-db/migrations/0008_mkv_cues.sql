-- Compact binary MKV Cues seek index cached per media file (CAR-90).
-- Eliminates seeking to the tail of multi-gigabyte MKV files on sleeping NAS HDDs.
CREATE TABLE media_seek_index (
    media_file_id TEXT PRIMARY KEY NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    file_mtime INTEGER NOT NULL,
    file_size INTEGER NOT NULL,
    cues_blob BLOB NOT NULL
);
