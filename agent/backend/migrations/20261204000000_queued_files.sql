-- The files attached to a queued message: a JSON array of their blocks, as the message stores them
-- once it's sent (see `attachments.rs`).
ALTER TABLE queued_messages ADD COLUMN files TEXT NOT NULL DEFAULT '[]';
