-- The vault's entries. Only what finds an entry is plain: the rest (its description and fields)
-- is sealed in body, bound to the row's id.
CREATE TABLE entries (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    -- The user it belongs to; NULL for a shared entry.
    owner INTEGER,
    body BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Names are unique per scope: among the shared entries, and among each user's own. NULLs are
-- distinct in a unique index, so shared entries are indexed as owner 0 (user ids start at 1).
CREATE UNIQUE INDEX entries_name ON entries (name, ifnull(owner, 0));
