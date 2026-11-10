-- Settings pages get a name: it identifies them in place of their path, and it's their route in the
-- package's settings (/settings/packages/<package>/<name>). Pages stay identified by their path.
-- The unique keys differ by kind, so they become partial indexes, and SQLite can't drop a table's
-- constraints, so the table is rebuilt.
--
-- The settings pages stored so far have no name, so they're dropped. Packages register their pages
-- every time they start, so they come back, named, when their package next starts.
CREATE TABLE pages_new (
    id INTEGER PRIMARY KEY,
    package TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'page' CHECK (kind IN ('page', 'settings')),
    -- Settings pages only.
    name TEXT CHECK ((kind = 'settings') = (name IS NOT NULL)),
    -- Path inside the package, starting with /.
    path TEXT NOT NULL,
    title TEXT NOT NULL,
    -- Set while the page is pinned to the top bar; pinned pages are shown in this order.
    pinned_at TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

INSERT INTO pages_new (id, package, kind, path, title, pinned_at, created_at, updated_at)
SELECT id, package, kind, path, title, pinned_at, created_at, updated_at
FROM pages
WHERE kind = 'page';

DROP TABLE pages;
ALTER TABLE pages_new RENAME TO pages;

CREATE UNIQUE INDEX pages_page_path ON pages (package, path) WHERE kind = 'page';
CREATE UNIQUE INDEX pages_settings_name ON pages (package, name) WHERE kind = 'settings';
