-- Script steps (see `automations.rs`): a step of a run can be a run of a script in the scripts
-- package rather than an agent session.

-- What does the step: `agent` (a session) or `script` (a script run).
ALTER TABLE run_steps ADD COLUMN kind TEXT NOT NULL DEFAULT 'agent';
-- The scripts package and its run, once started.
ALTER TABLE run_steps ADD COLUMN script_package TEXT;
ALTER TABLE run_steps ADD COLUMN script_run_id INTEGER;
