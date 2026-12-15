-- Read-only view of the words in the search index, one row per word and column (CAR-348).
-- It stores nothing: SQLite reads it from `media_items_fts` on demand. Search uses it to
-- correct a typo ("dnue" -> "dune") and to split a word typed without its hyphen
-- ("spiderman" -> "spider man"), only when the words as typed find nothing.
CREATE VIRTUAL TABLE media_items_fts_vocab USING fts5vocab(media_items_fts, 'col');
