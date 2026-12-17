---
name: tasks
description: "How to organize work into piqado tasks and hierarchical todos with dependencies, live progress summaries, and checkpoints. Use when planning, tracking, or switching between tickets in a piqado-connected session."
---

# tasks

Tasks own their Q&A board, summary, discussion history, checkpoints, and hierarchical todos. Follow-up sessions activating the same task inherit its full context.

## Lifecycle

1. Create or activate a task for the current ticket (`task_activate` / `session.set_active_task`). If you call `todo_manage` without `task_id`, `piqado` automatically uses the workspace's active session task (or creates a default workspace task).
2. Seed high-level planned tickets/layers with `todo_manage` (`action: "create"`, supporting batch `tasks[]` and nested `subtasks[]` / `steps[]`), keeping planned items (`ticket`, `layer`, `plan`, `ruling`, `research`) distinct from runtime steps (`step`, `review`, `fix`).
3. Populate `plan` and `active_form` as work starts (`status: "in_progress"`), and complete items with a concise one-paragraph `summary` (why + what) plus granular before/after production `code_example` when production code changed (never tests/docs). Pass `complete_children: true` when completing a parent and its subtasks together.
4. Wire `blocked_by` dependencies (or `blocked_reason` for external blockers); cyclic dependencies are rejected.
5. Create an individual `kind: "fix"` or `kind: "step"` item for each surviving finding from a scout, reviewer, or other agent.
6. Respect user-steered plans (`steered_by_user: true`) edited from the `piqado` TUI — unblock the happy path, add a step to the current layer (or a new layer with a new step) as needed, and record checkpoints when submitting plans or completing milestones.
