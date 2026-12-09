-- Moved or renamed files (CAR-129): a size match alone could pair two unrelated files of the
-- same size (empty files, files truncated or preallocated by a download). The note now keeps
-- the file's duration too, and a note only matches a file with the same duration.
-- Notes written before this have no duration: they match nothing and expire after 30 days.

ALTER TABLE vanished_files ADD COLUMN duration_seconds REAL;
