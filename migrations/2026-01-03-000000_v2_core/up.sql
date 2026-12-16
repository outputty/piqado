CREATE TABLE v2_projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    repo_root TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE v2_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES v2_projects(id) ON DELETE CASCADE,
    name TEXT,
    active_task_id TEXT,
    status TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_v2_sessions_project ON v2_sessions(project_id, updated_at DESC);

CREATE TABLE v2_tasks (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES v2_projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    status TEXT NOT NULL,
    hide_answered INTEGER NOT NULL DEFAULT 0,
    questions_json TEXT NOT NULL,
    sections_json TEXT NOT NULL,
    summary_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_v2_tasks_project ON v2_tasks(project_id, updated_at DESC);

CREATE TABLE v2_task_checkpoints (
    id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    task_id TEXT NOT NULL REFERENCES v2_tasks(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    summary TEXT NOT NULL,
    created_at TEXT NOT NULL,
    snapshot_json TEXT,
    UNIQUE(task_id, seq)
);

CREATE INDEX idx_v2_task_checkpoints_task ON v2_task_checkpoints(task_id, seq ASC);
