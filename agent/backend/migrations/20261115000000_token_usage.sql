-- The tokens a reply took, as the provider reported them: JSON `{input, output, cache_read,
-- cache_write}` on assistant messages, NULL where the provider sent none (a stopped or failed reply,
-- an older provider) and on the user's.
ALTER TABLE messages ADD COLUMN usage TEXT;

-- How full the session's context was at its last measured reply: the prompt and the reply in
-- tokens, and the window of the model that answered (NULL when its provider doesn't say). Kept on
-- the session so its list doesn't read the messages; NULL until a reply reports usage, and again
-- after a compaction, until the next one does.
ALTER TABLE sessions ADD COLUMN context_used INTEGER;
ALTER TABLE sessions ADD COLUMN context_window INTEGER;
