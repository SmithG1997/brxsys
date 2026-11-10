-- What a session talks to: a provider (the package's name), one of its models, and the effort
-- level. Unset until chosen; the page then uses the last choice.
ALTER TABLE sessions ADD COLUMN provider TEXT;
ALTER TABLE sessions ADD COLUMN model TEXT;
ALTER TABLE sessions ADD COLUMN effort TEXT;
