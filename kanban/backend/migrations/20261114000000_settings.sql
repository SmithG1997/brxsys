-- The kanban's own settings: one row, made here, so reading them never has to handle a missing
-- row. The first are how many agent sessions automations may run at once, in total, per board and
-- per task; NULL is no limit.
CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    max_agents INTEGER CHECK (max_agents IS NULL OR max_agents > 0),
    max_agents_per_board INTEGER CHECK (max_agents_per_board IS NULL OR max_agents_per_board > 0),
    max_agents_per_task INTEGER CHECK (max_agents_per_task IS NULL OR max_agents_per_task > 0),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

INSERT INTO settings (id, max_agents, max_agents_per_board, max_agents_per_task) VALUES (1, 4, 2, 2);
