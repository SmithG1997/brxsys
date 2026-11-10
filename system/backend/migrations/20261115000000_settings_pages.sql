-- Pages get a kind: `page` (shown in the shell, can be pinned) or `settings` (a section on the
-- package's settings page). The kind joins the unique key, so a package can have both at one path.
-- SQLite can't change a table's constraints, so the table is rebuilt.
CREATE TABLE pages_new (
    id INTEGER PRIMARY KEY,
    package TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'page' CHECK (kind IN ('page', 'settings')),
    -- Path inside the package, starting with /. A package registers each path once per kind.
    path TEXT NOT NULL,
    title TEXT NOT NULL,
    -- Set while the page is pinned to the top bar; pinned pages are shown in this order.
    pinned_at TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (package, kind, path)
);

INSERT INTO pages_new (id, package, path, title, pinned_at, created_at, updated_at)
SELECT id, package, path, title, pinned_at, created_at, updated_at FROM pages;

DROP TABLE pages;
ALTER TABLE pages_new RENAME TO pages;
