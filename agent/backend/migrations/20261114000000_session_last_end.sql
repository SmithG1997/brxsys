-- How the session's last run ended, for the packages that started it (e.g. the kanban's watchdog):
-- round_limit, error, end_turn or stopped; running while a run goes on (a restart cuts it off,
-- see `sessions::mark_cut_off`), NULL while it has never run. last_error is the error's text.
ALTER TABLE sessions ADD COLUMN last_end TEXT;
ALTER TABLE sessions ADD COLUMN last_error TEXT;
