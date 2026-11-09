CREATE TABLE packages (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    version TEXT NOT NULL,
    -- manifest.json as shipped, so fields read by later versions of the system are kept.
    manifest TEXT NOT NULL,
    -- Permissions granted at install, a JSON array of names.
    permissions TEXT NOT NULL,
    image_id TEXT NOT NULL,
    icon BLOB NOT NULL,
    icon_type TEXT NOT NULL,
    installed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
