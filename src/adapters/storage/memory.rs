use std::collections::HashMap;
use std::sync::RwLock;

use chrono::Utc;

use crate::domain::{
    DomainError, Project, Session, SyncCursor, Task, TaskCheckpoint, TaskSnapshot, TodoItem,
};
use crate::ports::Storage;

#[derive(Default)]
struct MemoryState {
    projects: HashMap<String, Project>,
    sessions: HashMap<String, Session>,
    tasks: HashMap<String, Task>,
    checkpoints: HashMap<String, Vec<TaskCheckpoint>>,
    todos: HashMap<String, TodoItem>,
    sync_cursors: HashMap<(String, String), SyncCursor>,
}

/// In-memory `Storage` adapter used for fast unit tests and conformance proof.
#[derive(Default)]
pub struct MemoryStore {
    state: RwLock<MemoryState>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Storage for MemoryStore {
    fn upsert_project(&self, project: Project) -> Result<Project, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        state.projects.insert(project.id.clone(), project.clone());
        Ok(project)
    }

    fn get_project(&self, project_id: &str) -> Result<Option<Project>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state.projects.get(project_id).cloned())
    }

    fn list_projects(&self) -> Result<Vec<Project>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        let mut items: Vec<Project> = state.projects.values().cloned().collect();
        items.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    fn upsert_session(&self, session: Session) -> Result<Session, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        if !state.projects.contains_key(&session.project_id) {
            return Err(DomainError::NotFound {
                entity: "project",
                id: session.project_id,
            });
        }
        state.sessions.insert(session.id.clone(), session.clone());
        Ok(session)
    }

    fn get_session(&self, session_id: &str) -> Result<Option<Session>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state.sessions.get(session_id).cloned())
    }

    fn list_sessions_by_project(&self, project_id: &str) -> Result<Vec<Session>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        let mut items: Vec<Session> = state
            .sessions
            .values()
            .filter(|s| s.project_id == project_id)
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    fn upsert_task(&self, task: Task) -> Result<Task, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        if !state.projects.contains_key(&task.project_id) {
            return Err(DomainError::NotFound {
                entity: "project",
                id: task.project_id,
            });
        }
        let mut stored = task.clone();
        stored.checkpoints = state.checkpoints.get(&task.id).cloned().unwrap_or_default();
        state.tasks.insert(stored.id.clone(), stored.clone());
        Ok(stored)
    }

    fn get_task(&self, task_id: &str) -> Result<Option<Task>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state.tasks.get(task_id).cloned().map(|mut t| {
            t.checkpoints = state.checkpoints.get(task_id).cloned().unwrap_or_default();
            t
        }))
    }

    fn list_tasks_by_project(&self, project_id: &str) -> Result<Vec<Task>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        let mut items: Vec<Task> = state
            .tasks
            .values()
            .filter(|t| t.project_id == project_id)
            .cloned()
            .map(|mut t| {
                t.checkpoints = state.checkpoints.get(&t.id).cloned().unwrap_or_default();
                t
            })
            .collect();
        items.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    fn append_checkpoint(
        &self,
        task_id: &str,
        kind: &str,
        summary: &str,
        snapshot: Option<TaskSnapshot>,
    ) -> Result<TaskCheckpoint, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        if !state.tasks.contains_key(task_id) {
            return Err(DomainError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        }
        let list = state.checkpoints.entry(task_id.to_string()).or_default();
        let next_seq = list.last().map(|c| c.seq + 1).unwrap_or(1);
        let cp = TaskCheckpoint {
            seq: next_seq,
            kind: kind.to_string(),
            summary: summary.to_string(),
            created_at: Utc::now().to_rfc3339(),
            snapshot,
        };
        list.push(cp.clone());
        Ok(cp)
    }

    fn list_checkpoints(&self, task_id: &str) -> Result<Vec<TaskCheckpoint>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state.checkpoints.get(task_id).cloned().unwrap_or_default())
    }

    fn upsert_todo(&self, todo: TodoItem) -> Result<TodoItem, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        if !state.projects.contains_key(&todo.project_id) {
            return Err(DomainError::NotFound {
                entity: "project",
                id: todo.project_id,
            });
        }
        if !state.tasks.contains_key(&todo.task_id) {
            return Err(DomainError::NotFound {
                entity: "task",
                id: todo.task_id,
            });
        }
        state.todos.insert(todo.id.clone(), todo.clone());
        Ok(todo)
    }

    fn get_todo(&self, todo_id: &str) -> Result<Option<TodoItem>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state.todos.get(todo_id).cloned())
    }

    fn delete_todo(&self, todo_id: &str) -> Result<bool, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state.todos.remove(todo_id).is_some())
    }

    fn list_todos_by_task(&self, task_id: &str) -> Result<Vec<TodoItem>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        let mut items: Vec<TodoItem> = state
            .todos
            .values()
            .filter(|t| t.task_id == task_id)
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    fn list_todos_by_project(&self, project_id: &str) -> Result<Vec<TodoItem>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        let mut items: Vec<TodoItem> = state
            .todos
            .values()
            .filter(|t| t.project_id == project_id)
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    fn get_sync_cursor(
        &self,
        project_id: &str,
        provider: &str,
    ) -> Result<Option<SyncCursor>, DomainError> {
        let state = self
            .state
            .read()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        Ok(state
            .sync_cursors
            .get(&(project_id.to_string(), provider.to_string()))
            .cloned())
    }

    fn upsert_sync_cursor(&self, cursor: SyncCursor) -> Result<SyncCursor, DomainError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| DomainError::Storage("memory store lock poisoned".to_string()))?;
        if !state.projects.contains_key(&cursor.project_id) {
            return Err(DomainError::NotFound {
                entity: "project",
                id: cursor.project_id,
            });
        }
        state.sync_cursors.insert(
            (cursor.project_id.clone(), cursor.provider.clone()),
            cursor.clone(),
        );
        Ok(cursor)
    }
}
