-- The limit per board counts tasks in flight instead of sessions: automations finish the tasks
-- they work on before taking up the next one (see `automations.rs`).

-- Whether the run's task is in flight: set when it gets a slot of its board, or taken over from
-- the run whose move started this one. A task is in flight while it has a running run with it.
ALTER TABLE runs ADD COLUMN in_flight INTEGER NOT NULL DEFAULT 0;

-- Runs that are already working on their task keep it.
UPDATE runs SET in_flight = 1
WHERE status = 'running'
    AND EXISTS (
        SELECT 1 FROM run_steps s WHERE s.run_id = runs.id AND s.status IN ('running', 'waiting')
    );

-- The board whose step started last: the next session goes to the boards after it, in turn.
ALTER TABLE automations ADD COLUMN last_board INTEGER;
