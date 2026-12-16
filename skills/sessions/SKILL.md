---
name: sessions
description: "How to attach and detach agent sessions in piqado, switch active tasks, and respect read-only disconnected sessions. Use when connecting an agent harness or managing multi-session project workflows."
---

# sessions

A session links a live agent process to a project and points at one active task at a time.

## Rules

1. Attach on startup (`session_attach` / `session.attach`) with `project_id` and `session_id`.
2. Switch focus with `task_activate` / `session.set_active_task`; connected TUI and web clients follow automatically.
3. Disconnects start a 5-second grace window so brief reloads survive without read-only flicker.
4. Once disconnected past the grace window, a session becomes `readonly`: read/inspect calls succeed, while mutating calls return `409 ReadOnlySession`.
