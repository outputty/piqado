use crate::domain::{DomainError, Project, Session, SyncCursor, Task, TaskCheckpoint, TodoItem};

/// Backend-agnostic persistence port.
///
/// Implementations (e.g. SQLite via Diesel, in-memory, Postgres, Turso/libSQL) live under
/// `src/adapters/storage/` and must pass the shared conformance test suite in `tests/v2_store.rs`.
pub trait Storage: Send + Sync {
    // --- Projects ---

    fn upsert_project(&self, project: Project) -> Result<Project, DomainError>;

    fn get_project(&self, project_id: &str) -> Result<Option<Project>, DomainError>;

    fn list_projects(&self) -> Result<Vec<Project>, DomainError>;

    // --- Sessions ---

    fn upsert_session(&self, session: Session) -> Result<Session, DomainError>;

    fn get_session(&self, session_id: &str) -> Result<Option<Session>, DomainError>;

    fn list_sessions_by_project(&self, project_id: &str) -> Result<Vec<Session>, DomainError>;

    // --- Tasks ---

    fn upsert_task(&self, task: Task) -> Result<Task, DomainError>;

    fn get_task(&self, task_id: &str) -> Result<Option<Task>, DomainError>;

    fn list_tasks_by_project(&self, project_id: &str) -> Result<Vec<Task>, DomainError>;

    fn append_checkpoint(
        &self,
        task_id: &str,
        kind: &str,
        summary: &str,
        snapshot: Option<crate::domain::TaskSnapshot>,
    ) -> Result<TaskCheckpoint, DomainError>;

    fn list_checkpoints(&self, task_id: &str) -> Result<Vec<TaskCheckpoint>, DomainError>;

    // --- Todos ---

    fn upsert_todo(&self, todo: TodoItem) -> Result<TodoItem, DomainError>;

    fn get_todo(&self, todo_id: &str) -> Result<Option<TodoItem>, DomainError>;

    fn delete_todo(&self, todo_id: &str) -> Result<bool, DomainError>;

    fn list_todos_by_task(&self, task_id: &str) -> Result<Vec<TodoItem>, DomainError>;

    fn list_todos_by_project(&self, project_id: &str) -> Result<Vec<TodoItem>, DomainError>;

    // --- Sync Cursors ---

    fn get_sync_cursor(
        &self,
        project_id: &str,
        provider: &str,
    ) -> Result<Option<SyncCursor>, DomainError>;

    fn upsert_sync_cursor(&self, cursor: SyncCursor) -> Result<SyncCursor, DomainError>;
}
