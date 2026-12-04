-- The notifications sent to each user, for the notification center: kept for a few days (the
-- backend sweeps older ones) and capped per user. AUTOINCREMENT, so a cleared notification's id is
-- never reused for another one.
CREATE TABLE notifications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    body TEXT,
    url TEXT,
    -- A new notification with the same tag replaces this one, as it does on the device.
    tag TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    -- Null until the user has seen it.
    seen_at TEXT
);

CREATE INDEX notifications_user_id ON notifications (user_id, id);
CREATE INDEX notifications_created_at ON notifications (created_at);
