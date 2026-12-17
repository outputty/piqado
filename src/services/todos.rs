use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::domain::{
    CreateTodoInput, DomainError, DomainEvent, SyncState, TodoFilter, TodoItem, TodoStatus,
    UpdateTodoInput,
};
use crate::ports::{EventBus, Storage};

#[derive(Clone)]
pub struct TodoService {
    storage: Arc<dyn Storage>,
    events: Arc<dyn EventBus>,
}

impl TodoService {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self { storage, events }
    }

    pub fn create(&self, input: CreateTodoInput) -> Result<TodoItem, DomainError> {
        let task = self
            .storage
            .get_task(&input.task_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "task",
                id: input.task_id.clone(),
            })?;

        let existing = self.storage.list_todos_by_task(&task.id)?;
        let id = match input.id.filter(|s| !s.trim().is_empty()) {
            Some(explicit) => explicit,
            None => self.next_short_id(existing.len())?,
        };

        let mut todo = TodoItem::new(id, &task.project_id, &task.id, input.kind, input.subject)?;

        let by_id: HashMap<&str, &TodoItem> = existing.iter().map(|t| (t.id.as_str(), t)).collect();

        if let Some(ref parent_id) = input.parent_id {
            if parent_id == &todo.id {
                return Err(DomainError::Validation(
                    "todo cannot be its own parent".to_string(),
                ));
            }
            if !by_id.contains_key(parent_id.as_str()) {
                return Err(DomainError::NotFound {
                    entity: "todo",
                    id: parent_id.clone(),
                });
            }
            todo.parent_id = Some(parent_id.clone());
        }

        let mut dedup_blockers = Vec::new();
        let mut seen = HashSet::new();
        for blocker_id in input.blocked_by {
            if blocker_id == todo.id {
                return Err(DomainError::Validation(format!(
                    "todo '{}' cannot block itself",
                    todo.id
                )));
            }
            if !by_id.contains_key(blocker_id.as_str()) {
                return Err(DomainError::NotFound {
                    entity: "todo",
                    id: blocker_id,
                });
            }
            if seen.insert(blocker_id.clone()) {
                dedup_blockers.push(blocker_id);
            }
        }
        todo.blocked_by = dedup_blockers;

        if let Some(status) = input.status {
            todo.status = status;
        }
        todo.description = input.description;
        todo.active_form = input.active_form;
        todo.owner = input.owner;
        todo.plan = input.plan;
        todo.summary = input.summary;
        todo.code_example = input.code_example;
        todo.blocked_reason = input.blocked_reason;
        todo.pr_url = input.pr_url;
        todo.metadata = input.metadata;
        todo.external = input.external;

        let saved = self.storage.upsert_todo(todo)?;
        self.emit_upserted(&saved);

        for mut sub in input.subtasks {
            if sub.task_id.trim().is_empty() {
                sub.task_id = saved.task_id.clone();
            }
            sub.parent_id = Some(saved.id.clone());
            self.create(sub)?;
        }
        for mut step in input.steps {
            if step.task_id.trim().is_empty() {
                step.task_id = saved.task_id.clone();
            }
            step.parent_id = Some(saved.id.clone());
            self.create(step)?;
        }

        Ok(saved)
    }

    /// Creates a batch of root todos (and any nested `subtasks`/`steps`) under `task_id`,
    /// returning every created item in creation order.
    pub fn create_batch(
        &self,
        task_id: &str,
        inputs: Vec<CreateTodoInput>,
    ) -> Result<Vec<TodoItem>, DomainError> {
        let mut created = Vec::new();
        for mut input in inputs {
            if input.task_id.trim().is_empty() {
                input.task_id = task_id.to_string();
            }
            created.push(self.create(input)?);
        }
        Ok(created)
    }

    /// Removes all todos belonging to `task_id` and emits `TodoDeleted` for each.
    pub fn clear(&self, task_id: &str) -> Result<usize, DomainError> {
        let items = self.storage.list_todos_by_task(task_id)?;
        let mut count = 0;
        for item in items {
            if self.storage.delete_todo(&item.id)? {
                count += 1;
                self.events.publish(
                    &item.project_id,
                    None,
                    Some(&item.task_id),
                    DomainEvent::TodoDeleted {
                        project_id: item.project_id.clone(),
                        task_id: item.task_id.clone(),
                        todo_id: item.id,
                    },
                );
            }
        }
        Ok(count)
    }

    fn next_short_id(&self, hint: usize) -> Result<String, DomainError> {
        let start = hint.saturating_add(1);
        for n in start..start.saturating_add(1000) {
            let candidate = n.to_string();
            if self.storage.get_todo(&candidate)?.is_none() {
                return Ok(candidate);
            }
        }
        Ok(format!("todo-{}", Uuid::new_v4().simple()))
    }

    pub fn get(&self, todo_id: &str) -> Result<TodoItem, DomainError> {
        self.storage
            .get_todo(todo_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "todo",
                id: todo_id.to_string(),
            })
    }

    pub fn list_by_task(
        &self,
        task_id: &str,
        filter: TodoFilter,
    ) -> Result<Vec<TodoItem>, DomainError> {
        let items = self.storage.list_todos_by_task(task_id)?;
        Ok(apply_filter(items, filter))
    }

    pub fn list_by_project(
        &self,
        project_id: &str,
        filter: TodoFilter,
    ) -> Result<Vec<TodoItem>, DomainError> {
        let items = self.storage.list_todos_by_project(project_id)?;
        Ok(apply_filter(items, filter))
    }

    pub fn update(&self, todo_id: &str, input: UpdateTodoInput) -> Result<TodoItem, DomainError> {
        let mut todo = self.get(todo_id)?;
        let siblings = self.storage.list_todos_by_task(&todo.task_id)?;
        let by_id: HashMap<&str, &TodoItem> = siblings.iter().map(|t| (t.id.as_str(), t)).collect();

        if let Some(new_parent) = input.parent_id {
            match new_parent {
                None => todo.parent_id = None,
                Some(ref pid) => {
                    if pid == &todo.id {
                        return Err(DomainError::Validation(
                            "todo cannot be its own parent".to_string(),
                        ));
                    }
                    if !by_id.contains_key(pid.as_str()) {
                        return Err(DomainError::NotFound {
                            entity: "todo",
                            id: pid.clone(),
                        });
                    }
                    if would_create_parent_cycle(&by_id, &todo.id, pid) {
                        return Err(DomainError::Validation(format!(
                            "setting parent '{}' on '{}' would create a parent cycle",
                            pid, todo.id
                        )));
                    }
                    todo.parent_id = Some(pid.clone());
                }
            }
        }

        if let Some(kind) = input.kind {
            todo.kind = kind;
        }
        if let Some(subject) = input.subject {
            let trimmed = subject.trim();
            if trimmed.is_empty() {
                return Err(DomainError::Validation(
                    "todo subject must not be empty".to_string(),
                ));
            }
            todo.subject = trimmed.to_string();
        }
        if let Some(description) = input.description {
            todo.description = description;
        }
        if let Some(active_form) = input.active_form {
            todo.active_form = active_form;
        }
        if let Some(owner) = input.owner {
            todo.owner = owner;
        }
        if let Some(steered) = input.steered_by_user {
            todo.steered_by_user = steered;
        }
        if let Some(status) = input.status {
            todo.status = status;
        }
        if let Some(plan) = input.plan {
            todo.plan = plan;
        }
        if let Some(summary) = input.summary {
            todo.summary = summary;
        }
        if let Some(code_example) = input.code_example {
            todo.code_example = code_example;
        }
        if let Some(blocked_reason) = input.blocked_reason {
            todo.blocked_reason = blocked_reason;
        }
        if let Some(pr_url) = input.pr_url {
            todo.pr_url = pr_url;
        }
        if let Some(metadata) = input.metadata {
            todo.metadata = metadata;
        }

        if !input.remove_blocked_by.is_empty() {
            let remove_set: HashSet<&str> =
                input.remove_blocked_by.iter().map(String::as_str).collect();
            todo.blocked_by
                .retain(|id| !remove_set.contains(id.as_str()));
        }

        for blocker_id in input.add_blocked_by {
            if blocker_id == todo.id {
                return Err(DomainError::Validation(format!(
                    "todo '{}' cannot block itself",
                    todo.id
                )));
            }
            if !by_id.contains_key(blocker_id.as_str()) {
                return Err(DomainError::NotFound {
                    entity: "todo",
                    id: blocker_id,
                });
            }
            if !todo.blocked_by.contains(&blocker_id) {
                if would_create_blocked_cycle(&by_id, &todo.id, &blocker_id) {
                    return Err(DomainError::Validation(format!(
                        "adding blocked_by '{}' on '{}' would create a dependency cycle",
                        blocker_id, todo.id
                    )));
                }
                todo.blocked_by.push(blocker_id);
            }
        }

        if let Some(ref mut ext) = todo.external {
            if ext.sync_state == SyncState::Synced {
                ext.sync_state = SyncState::PendingPush;
            }
        }
        todo.updated_at = Utc::now().to_rfc3339();

        let saved = self.storage.upsert_todo(todo)?;
        self.emit_upserted(&saved);

        if input.complete_children && saved.status == TodoStatus::Completed {
            self.complete_descendants(&saved.task_id, &saved.id)?;
        }

        Ok(saved)
    }

    pub fn delete(&self, todo_id: &str) -> Result<bool, DomainError> {
        let Some(existing) = self.storage.get_todo(todo_id)? else {
            return Ok(false);
        };
        let siblings = self.storage.list_todos_by_task(&existing.task_id)?;
        for mut item in siblings {
            if item.id == todo_id {
                continue;
            }
            let mut changed = false;
            if item.parent_id.as_deref() == Some(todo_id) {
                item.parent_id = existing.parent_id.clone();
                changed = true;
            }
            let before = item.blocked_by.len();
            item.blocked_by.retain(|b| b != todo_id);
            if item.blocked_by.len() != before {
                changed = true;
            }
            if changed {
                item.updated_at = Utc::now().to_rfc3339();
                let updated = self.storage.upsert_todo(item)?;
                self.emit_upserted(&updated);
            }
        }

        let deleted = self.storage.delete_todo(todo_id)?;
        if deleted {
            self.events.publish(
                &existing.project_id,
                None,
                Some(&existing.task_id),
                DomainEvent::TodoDeleted {
                    project_id: existing.project_id.clone(),
                    task_id: existing.task_id.clone(),
                    todo_id: existing.id,
                },
            );
        }
        Ok(deleted)
    }

    fn complete_descendants(&self, task_id: &str, root_id: &str) -> Result<(), DomainError> {
        let all = self.storage.list_todos_by_task(task_id)?;
        let mut children_map: HashMap<&str, Vec<&TodoItem>> = HashMap::new();
        for item in &all {
            if let Some(ref pid) = item.parent_id {
                children_map.entry(pid.as_str()).or_default().push(item);
            }
        }

        let mut queue = VecDeque::new();
        queue.push_back(root_id);
        let mut visited = HashSet::new();
        visited.insert(root_id.to_string());

        let mut to_complete = Vec::new();
        while let Some(curr) = queue.pop_front() {
            if let Some(kids) = children_map.get(curr) {
                for kid in kids {
                    if visited.insert(kid.id.clone()) {
                        queue.push_back(kid.id.as_str());
                        if !kid.status.is_terminal() {
                            to_complete.push((*kid).clone());
                        }
                    }
                }
            }
        }

        let now = Utc::now().to_rfc3339();
        for mut kid in to_complete {
            kid.status = TodoStatus::Completed;
            if let Some(ref mut ext) = kid.external {
                if ext.sync_state == SyncState::Synced {
                    ext.sync_state = SyncState::PendingPush;
                }
            }
            kid.updated_at = now.clone();
            let saved = self.storage.upsert_todo(kid)?;
            self.emit_upserted(&saved);
        }
        Ok(())
    }

    fn emit_upserted(&self, todo: &TodoItem) {
        self.events.publish(
            &todo.project_id,
            None,
            Some(&todo.task_id),
            DomainEvent::TodoUpserted {
                project_id: todo.project_id.clone(),
                task_id: todo.task_id.clone(),
                todo_id: todo.id.clone(),
                title: todo.subject.clone(),
                status: todo.status.as_str().to_string(),
                steered_by_user: todo.steered_by_user,
                plan: todo.plan.clone(),
            },
        );
    }
}

/// Returns true if setting `todo_id.parent_id = candidate_parent` creates a cycle.
fn would_create_parent_cycle(
    by_id: &HashMap<&str, &TodoItem>,
    todo_id: &str,
    candidate_parent: &str,
) -> bool {
    let mut curr = Some(candidate_parent);
    let mut visited = HashSet::new();
    while let Some(id) = curr {
        if id == todo_id {
            return true;
        }
        if !visited.insert(id) {
            return true;
        }
        curr = by_id.get(id).and_then(|t| t.parent_id.as_deref());
    }
    false
}

/// Returns true if adding `todo_id -> blocked_by -> candidate_blocker` creates a cycle
/// (i.e. `candidate_blocker` transitively depends on `todo_id`).
fn would_create_blocked_cycle(
    by_id: &HashMap<&str, &TodoItem>,
    todo_id: &str,
    candidate_blocker: &str,
) -> bool {
    let mut stack = vec![candidate_blocker];
    let mut visited = HashSet::new();
    while let Some(curr) = stack.pop() {
        if curr == todo_id {
            return true;
        }
        if !visited.insert(curr) {
            continue;
        }
        if let Some(item) = by_id.get(curr) {
            for dep in &item.blocked_by {
                stack.push(dep.as_str());
            }
        }
    }
    false
}

fn is_effectively_blocked(item: &TodoItem, by_id: &HashMap<&str, &TodoItem>) -> bool {
    if item.status == TodoStatus::Blocked {
        return true;
    }
    if item.status != TodoStatus::Pending {
        return false;
    }
    if item
        .blocked_reason
        .as_deref()
        .is_some_and(|r| !r.trim().is_empty())
    {
        return true;
    }
    item.blocked_by.iter().any(|dep_id| {
        by_id
            .get(dep_id.as_str())
            .is_some_and(|dep| !dep.status.is_terminal())
    })
}

fn apply_filter(items: Vec<TodoItem>, filter: TodoFilter) -> Vec<TodoItem> {
    if filter == TodoFilter::All {
        return items;
    }
    let by_id: HashMap<&str, &TodoItem> = items.iter().map(|t| (t.id.as_str(), t)).collect();
    let keep_ids: HashSet<String> = items
        .iter()
        .filter(|item| match filter {
            TodoFilter::All => true,
            TodoFilter::Active => item.status == TodoStatus::InProgress,
            TodoFilter::Completed => item.status == TodoStatus::Completed,
            TodoFilter::Blocked => is_effectively_blocked(item, &by_id),
            TodoFilter::Unblocked => {
                item.status == TodoStatus::Pending && !is_effectively_blocked(item, &by_id)
            }
        })
        .map(|item| item.id.clone())
        .collect();
    items
        .into_iter()
        .filter(|item| keep_ids.contains(&item.id))
        .collect()
}
