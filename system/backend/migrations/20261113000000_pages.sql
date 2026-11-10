-- Pages: URLs inside a package that the shell can show, registered by the packages themselves.
-- No foreign key: dev tunnels register pages too, and they have no package row.
CREATE TABLE pages (
    id INTEGER PRIMARY KEY,
    package TEXT NOT NULL,
    -- Path inside the package, starting with /. A package registers each path once.
    path TEXT NOT NULL,
    title TEXT NOT NULL,
    -- Set while the page is pinned to the top bar; pinned pages are shown in this order.
    pinned_at TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (package, path)
);
