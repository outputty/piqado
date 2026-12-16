CREATE TABLE checkpoints (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id TEXT NOT NULL REFERENCES boards(board_id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    summary TEXT NOT NULL,
    created_at TEXT NOT NULL,
    snapshot_json TEXT NOT NULL,
    UNIQUE(board_id, seq)
);

CREATE INDEX idx_checkpoints_board ON checkpoints(board_id, seq);
