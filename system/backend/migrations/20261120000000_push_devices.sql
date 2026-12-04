-- Web Push: the browsers (devices) a user registered for notifications, with the subscription
-- `pushManager.subscribe` gave them. The VAPID key pair they're subscribed with is in `settings`.
-- AUTOINCREMENT, so a deleted device's id is never reused for another one.
CREATE TABLE push_devices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The push service's URL for this subscription; a browser has one per system.
    endpoint TEXT NOT NULL UNIQUE,
    -- The subscription's keys, base64url as the browser gives them: its P-256 public key and the
    -- auth secret the payloads are encrypted with.
    p256dh TEXT NOT NULL,
    auth TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    -- When a notification was last sent to it.
    last_used_at TEXT
);

CREATE INDEX push_devices_user_id ON push_devices (user_id);
