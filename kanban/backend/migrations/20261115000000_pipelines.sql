-- Each column's pipeline: a graph of nodes, drawn freely in the editor. A task entering the column
-- starts at the start node and follows the links out of the nodes' outputs: agent steps, parallel
-- branches, waits for all, and the ends (move the task to a column, or flag it). Only the
-- configuration lives here; runs come later. Everything goes with its column.

-- What's set for the pipeline as a whole. A column without a row has an empty, enabled pipeline.
CREATE TABLE pipelines (
    column_id INTEGER PRIMARY KEY REFERENCES columns (id) ON DELETE CASCADE,
    -- Off: it's kept, but tasks entering the column don't start it.
    enabled INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- AUTOINCREMENT: runs will point at nodes, so a deleted node's id must never come back.
CREATE TABLE pipeline_nodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    column_id INTEGER NOT NULL REFERENCES columns (id) ON DELETE CASCADE,
    -- start, agent, parallel, join, move or fail.
    kind TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    -- Where it is on the editor's canvas.
    x REAL NOT NULL DEFAULT 0,
    y REAL NOT NULL DEFAULT 0,
    -- JSON, what's set for its kind, e.g. an agent step's prompt.
    config TEXT NOT NULL DEFAULT '{}',
    -- Where a move node moves the task; a real reference, so a deleted column clears it.
    target_column_id INTEGER REFERENCES columns (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX pipeline_nodes_by_column ON pipeline_nodes (column_id);

-- A link from one of a node's outputs (e.g. an agent step's "failure") into another node.
CREATE TABLE pipeline_edges (
    from_node_id INTEGER NOT NULL REFERENCES pipeline_nodes (id) ON DELETE CASCADE,
    from_port TEXT NOT NULL,
    to_node_id INTEGER NOT NULL REFERENCES pipeline_nodes (id) ON DELETE CASCADE,
    PRIMARY KEY (from_node_id, from_port, to_node_id),
    CHECK (from_node_id != to_node_id)
);

CREATE INDEX pipeline_edges_to ON pipeline_edges (to_node_id);
