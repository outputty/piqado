CREATE TABLE boards (
    board_id      TEXT PRIMARY KEY NOT NULL,
    workspace_key TEXT NOT NULL,
    workspace_dir TEXT NOT NULL,
    session_id    TEXT,
    hide_answered INTEGER NOT NULL DEFAULT 0,
    summary_json  TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    archived_at   TEXT
);

CREATE UNIQUE INDEX idx_boards_active_workspace
    ON boards (workspace_key)
    WHERE archived_at IS NULL;

CREATE INDEX idx_boards_archived_workspace
    ON boards (workspace_key, archived_at)
    WHERE archived_at IS NOT NULL;

CREATE TABLE sections (
    board_id      TEXT NOT NULL REFERENCES boards(board_id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    name          TEXT NOT NULL,
    preamble      TEXT,
    messages_json TEXT NOT NULL,
    PRIMARY KEY (board_id, name)
);

CREATE TABLE questions (
    board_id     TEXT NOT NULL REFERENCES boards(board_id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    code         TEXT NOT NULL,
    parent_code  TEXT,
    section_name TEXT,
    status       TEXT NOT NULL,
    question     TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    PRIMARY KEY (board_id, code),
    FOREIGN KEY (board_id, parent_code) REFERENCES questions(board_id, code) ON DELETE CASCADE
);

CREATE INDEX idx_questions_board_pos ON questions (board_id, position);
CREATE INDEX idx_questions_board_status ON questions (board_id, status);
