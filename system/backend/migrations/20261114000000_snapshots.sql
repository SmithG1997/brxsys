CREATE TABLE snapshots (
    -- AUTOINCREMENT never reuses an id, so a new snapshot can't meet a deleted one's image tag
    -- (`snap-<id>`) or archive (`<id>.tar`) if removing those failed.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    package TEXT NOT NULL,
    label TEXT,
    -- The package's record when the snapshot was taken, so restoring puts all of it back.
    version TEXT NOT NULL,
    manifest TEXT NOT NULL,
    permissions TEXT NOT NULL,
    image_id TEXT NOT NULL,
    icon BLOB NOT NULL,
    icon_type TEXT NOT NULL,
    -- Size of the data archive, in bytes.
    size INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX snapshots_package ON snapshots (package);
