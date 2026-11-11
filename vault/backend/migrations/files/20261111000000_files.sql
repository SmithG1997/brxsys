-- File fields' contents, sealed and bound to the row's id. Entries point to them by id; they're
-- apart so that listing entries never loads them.
CREATE TABLE files (
    id TEXT PRIMARY KEY,
    content BLOB NOT NULL
);
