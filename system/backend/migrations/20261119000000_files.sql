-- The system file store: files anyone authenticated can upload and download at /api/files/<id>.
-- The bytes are in $DATA_DIR/files/<id>. Files are kept forever.
CREATE TABLE files (
    -- Random, 32 lowercase hex characters (128 bits), so ids can't be guessed.
    id TEXT PRIMARY KEY,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    -- Who uploaded it, from the caller: a user, a package, or both (a user inside a package). Kept
    -- as names, without foreign keys, so a file outlives its uploader.
    created_by_user TEXT,
    created_by_package TEXT
);
