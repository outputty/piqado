CREATE TABLE IF NOT EXISTS v2_todos (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES v2_projects(id) ON DELETE CASCADE,
    task_id TEXT NOT NULL REFERENCES v2_tasks(id) ON DELETE CASCADE,
    parent_id TEXT,
    kind TEXT NOT NULL,
    subject TEXT NOT NULL,
    status TEXT NOT NULL,
    plan TEXT,
    summary TEXT,
    code_example TEXT,
    blocked_by_json TEXT NOT NULL DEFAULT '[]',
    blocked_reason TEXT,
    pr_url TEXT,
    external_provider TEXT,
    external_id TEXT,
    external_url TEXT,
    external_etag TEXT,
    sync_state TEXT NOT NULL DEFAULT 'local_only',
    last_synced_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_v2_todos_task ON v2_todos(task_id);
CREATE INDEX IF NOT EXISTS idx_v2_todos_project ON v2_todos(project_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_v2_todos_external
    ON v2_todos(project_id, external_provider, external_id)
    WHERE external_provider IS NOT NULL AND external_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS v2_sync_cursors (
    project_id TEXT NOT NULL REFERENCES v2_projects(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    cursor TEXT,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (project_id, provider)
);
