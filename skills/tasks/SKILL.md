---
name: tasks
description: "How to organize work into piqado tasks and hierarchical todos with dependencies, live progress summaries, and checkpoints. Use when planning, tracking, or switching between tickets in a piqado-connected session."
---

# tasks

Tasks own their Q&A board, summary, discussion history, checkpoints, and hierarchical todos. Follow-up sessions activating the same task inherit its full context.

## Lifecycle

1. Create or activate a task for the current ticket (`task_activate` / `session.set_active_task`).
2. Keep high-level planned tickets/layers separate from runtime execution steps.
3. Wire `blocked_by` dependencies between tasks/todos; cyclic dependencies are rejected.
4. Record concise checkpoints when submitting plans or completing major milestones.
