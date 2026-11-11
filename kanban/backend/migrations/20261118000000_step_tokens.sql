-- The key a step's agent session reports how it went with (`POST /api/steps/{id}/finish`): only
-- the session is told it, so nothing else can finish the step. NULL until the step starts.
ALTER TABLE run_steps ADD COLUMN token TEXT;
