---
name: tasks
description: "How to organize work into piqado tasks and hierarchical todos with dependencies, live progress summaries, and checkpoints. Use when planning, tracking, or switching between tickets in a piqado-connected session."
---

# tasks

Tasks own their Q&A board, summary, discussion history, checkpoints, and hierarchical todos. Follow-up sessions activating the same task inherit its full context.

## Tool mechanics

1. **Task scope**: Create or activate a task with `task_activate` (or `session.set_active_task`). Calling `todo_manage` without `task_id` automatically targets the workspace's active session task (or creates a default workspace task).
2. **Hierarchy & batch creation**: Call `todo_manage` with `action: "create"` for a single item, or pass `tasks[]` with nested `subtasks[]` and `steps[]` to seed a tree in one call. Planned items (`ticket`, `layer`, `plan`, `ruling`, `research`) and runtime steps (`step`, `review`, `fix`) can be filtered separately via `include_steps`.
3. **Progress & completion**: Update items with `action: "update"` (`status`, `plan`, `active_form`, `summary`, `code_example`, `url`, `metadata`). Pass `complete_children: true` to complete a parent and its non-deleted children together. Use `action: "clear"` to clear a task's todos.
4. **Dependencies**: Wire `blocked_by` (array of todo IDs) or `blocked_reason` (freeform external blocker). Cyclic parent or `blocked_by` graphs are rejected.
5. **User steering & checkpoints**: Items edited from the `piqado` TUI carry `steered_by_user: true` and emit live `todo.upserted` deltas. Record checkpoints when saving plans or milestones.
