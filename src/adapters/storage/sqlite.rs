use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use diesel_migrations::MigrationHarness;

use crate::domain::question::{Question, Section, Summary};
use crate::domain::{
    DomainError, ExternalLink, Project, Session, SessionStatus, SyncCursor, SyncState, Task,
    TaskCheckpoint, TaskSnapshot, TaskStatus, TodoItem, TodoKind, TodoStatus,
};
use crate::ports::Storage;
use crate::schema::{
    v2_projects, v2_sessions, v2_sync_cursors, v2_task_checkpoints, v2_tasks, v2_todos,
};
use crate::store::MIGRATIONS;

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = v2_projects)]
#[diesel(check_for_backend(diesel::sqlite::Sqlite))]
struct ProjectRow {
    id: String,
    name: String,
    repo_root: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = v2_sessions)]
#[diesel(check_for_backend(diesel::sqlite::Sqlite))]
struct SessionRow {
    id: String,
    project_id: String,
    name: Option<String>,
    active_task_id: Option<String>,
    status: String,
    last_seen_at: String,
    created_at: String,
    updated_at: String,
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = v2_tasks)]
#[diesel(check_for_backend(diesel::sqlite::Sqlite))]
struct TaskRow {
    id: String,
    project_id: String,
    title: String,
    status: String,
    hide_answered: i32,
    questions_json: String,
    sections_json: String,
    summary_json: String,
    created_at: String,
    updated_at: String,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = v2_task_checkpoints)]
#[diesel(check_for_backend(diesel::sqlite::Sqlite))]
struct CheckpointRow {
    #[allow(dead_code)]
    id: i32,
    #[allow(dead_code)]
    task_id: String,
    seq: i32,
    kind: String,
    summary: String,
    created_at: String,
    snapshot_json: Option<String>,
}

#[derive(Insertable)]
#[diesel(table_name = v2_task_checkpoints)]
struct NewCheckpointRow<'a> {
    task_id: &'a str,
    seq: i32,
    kind: &'a str,
    summary: &'a str,
    created_at: &'a str,
    snapshot_json: Option<String>,
}

#[derive(Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = v2_todos)]
#[diesel(treat_none_as_null = true)]
#[diesel(check_for_backend(diesel::sqlite::Sqlite))]
struct TodoRow {
    id: String,
    project_id: String,
    task_id: String,
    parent_id: Option<String>,
    kind: String,
    subject: String,
    status: String,
    plan: Option<String>,
    summary: Option<String>,
    code_example: Option<String>,
    blocked_by_json: String,
    blocked_reason: Option<String>,
    pr_url: Option<String>,
    external_provider: Option<String>,
    external_id: Option<String>,
    external_url: Option<String>,
    external_etag: Option<String>,
    sync_state: String,
    last_synced_at: Option<String>,
    created_at: String,
    updated_at: String,
    description: Option<String>,
    active_form: Option<String>,
    owner: Option<String>,
    steered_by_user: i32,
    metadata_json: Option<String>,
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = v2_sync_cursors)]
#[diesel(check_for_backend(diesel::sqlite::Sqlite))]
struct SyncCursorRow {
    project_id: String,
    provider: String,
    cursor: Option<String>,
    updated_at: String,
}

fn todo_from_row(row: TodoRow) -> Result<TodoItem, DomainError> {
    let blocked_by: Vec<String> = serde_json::from_str(&row.blocked_by_json)
        .map_err(|e| DomainError::Storage(format!("parse todo blocked_by: {e}")))?;
    let external = match (row.external_provider, row.external_id) {
        (Some(provider), Some(external_id)) => Some(ExternalLink {
            provider,
            external_id,
            external_url: row.external_url,
            etag: row.external_etag,
            sync_state: SyncState::parse(&row.sync_state)?,
            last_synced_at: row.last_synced_at,
        }),
        _ => None,
    };
    let metadata: Option<serde_json::Value> = row
        .metadata_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|e| DomainError::Storage(format!("parse todo metadata: {e}")))?;
    Ok(TodoItem {
        id: row.id,
        project_id: row.project_id,
        task_id: row.task_id,
        parent_id: row.parent_id,
        kind: TodoKind::parse(&row.kind)?,
        subject: row.subject,
        description: row.description,
        active_form: row.active_form,
        owner: row.owner,
        steered_by_user: row.steered_by_user != 0,
        status: TodoStatus::parse(&row.status)?,
        plan: row.plan,
        summary: row.summary,
        code_example: row.code_example,
        blocked_by,
        blocked_reason: row.blocked_reason,
        pr_url: row.pr_url,
        metadata,
        external,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn todo_to_row(todo: &TodoItem) -> Result<TodoRow, DomainError> {
    let blocked_by_json = serde_json::to_string(&todo.blocked_by)
        .map_err(|e| DomainError::Storage(format!("serialize todo blocked_by: {e}")))?;
    let metadata_json = todo
        .metadata
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| DomainError::Storage(format!("serialize todo metadata: {e}")))?;
    let (external_provider, external_id, external_url, external_etag, sync_state, last_synced_at) =
        match &todo.external {
            Some(ext) => (
                Some(ext.provider.clone()),
                Some(ext.external_id.clone()),
                ext.external_url.clone(),
                ext.etag.clone(),
                ext.sync_state.as_str().to_string(),
                ext.last_synced_at.clone(),
            ),
            None => (
                None,
                None,
                None,
                None,
                SyncState::LocalOnly.as_str().to_string(),
                None,
            ),
        };
    Ok(TodoRow {
        id: todo.id.clone(),
        project_id: todo.project_id.clone(),
        task_id: todo.task_id.clone(),
        parent_id: todo.parent_id.clone(),
        kind: todo.kind.as_str().to_string(),
        subject: todo.subject.clone(),
        status: todo.status.as_str().to_string(),
        plan: todo.plan.clone(),
        summary: todo.summary.clone(),
        code_example: todo.code_example.clone(),
        blocked_by_json,
        blocked_reason: todo.blocked_reason.clone(),
        pr_url: todo.pr_url.clone(),
        external_provider,
        external_id,
        external_url,
        external_etag,
        sync_state,
        last_synced_at,
        created_at: todo.created_at.clone(),
        updated_at: todo.updated_at.clone(),
        description: todo.description.clone(),
        active_form: todo.active_form.clone(),
        owner: todo.owner.clone(),
        steered_by_user: i32::from(todo.steered_by_user),
        metadata_json,
    })
}

/// Diesel SQLite (WAL mode) implementation of `ports::Storage`.
pub struct SqliteStore {
    db_path: PathBuf,
    conn: Mutex<SqliteConnection>,
}

impl SqliteStore {
    pub fn open(db_path: impl Into<PathBuf>) -> Result<Self, DomainError> {
        let db_path = db_path.into();
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| DomainError::Storage(format!("create db dir: {e}")))?;
            }
        }
        let db_url = db_path.to_string_lossy().into_owned();
        let mut conn = SqliteConnection::establish(&db_url)
            .map_err(|e| DomainError::Storage(format!("sqlite connect: {e}")))?;
        conn.batch_execute(
            "PRAGMA journal_mode = WAL;\n\
             PRAGMA synchronous = NORMAL;\n\
             PRAGMA foreign_keys = ON;\n\
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| DomainError::Storage(format!("sqlite pragmas: {e}")))?;
        conn.run_pending_migrations(MIGRATIONS)
            .map_err(|e| DomainError::Storage(format!("sqlite migrations: {e}")))?;
        Ok(Self {
            db_path,
            conn: Mutex::new(conn),
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, SqliteConnection>, DomainError> {
        self.conn
            .lock()
            .map_err(|_| DomainError::Storage("sqlite connection lock poisoned".to_string()))
    }
}

impl From<ProjectRow> for Project {
    fn from(r: ProjectRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            repo_root: r.repo_root,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

impl TryFrom<SessionRow> for Session {
    type Error = DomainError;

    fn try_from(r: SessionRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: r.id,
            project_id: r.project_id,
            name: r.name,
            active_task_id: r.active_task_id,
            status: SessionStatus::parse(&r.status)?,
            last_seen_at: r.last_seen_at,
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
    }
}

fn task_from_row(r: TaskRow, checkpoints: Vec<TaskCheckpoint>) -> Result<Task, DomainError> {
    let questions: Vec<Question> = serde_json::from_str(&r.questions_json)
        .map_err(|e| DomainError::Storage(format!("deserialize questions: {e}")))?;
    let sections: Vec<Section> = serde_json::from_str(&r.sections_json)
        .map_err(|e| DomainError::Storage(format!("deserialize sections: {e}")))?;
    let summary: Summary = serde_json::from_str(&r.summary_json)
        .map_err(|e| DomainError::Storage(format!("deserialize summary: {e}")))?;
    Ok(Task {
        id: r.id,
        project_id: r.project_id,
        title: r.title,
        status: TaskStatus::parse(&r.status)?,
        hide_answered: r.hide_answered != 0,
        questions,
        sections,
        summary,
        checkpoints,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}

fn checkpoint_from_row(r: CheckpointRow) -> Result<TaskCheckpoint, DomainError> {
    let snapshot = match r.snapshot_json {
        Some(json) => Some(
            serde_json::from_str::<TaskSnapshot>(&json)
                .map_err(|e| DomainError::Storage(format!("deserialize snapshot: {e}")))?,
        ),
        None => None,
    };
    Ok(TaskCheckpoint {
        seq: r.seq,
        kind: r.kind,
        summary: r.summary,
        created_at: r.created_at,
        snapshot,
    })
}

fn load_checkpoints_on(
    conn: &mut SqliteConnection,
    tid: &str,
) -> Result<Vec<TaskCheckpoint>, DomainError> {
    let rows = v2_task_checkpoints::table
        .filter(v2_task_checkpoints::task_id.eq(tid))
        .order(v2_task_checkpoints::seq.asc())
        .select(CheckpointRow::as_select())
        .load::<CheckpointRow>(conn)
        .map_err(|e| DomainError::Storage(format!("load checkpoints: {e}")))?;
    rows.into_iter().map(checkpoint_from_row).collect()
}

impl Storage for SqliteStore {
    fn upsert_project(&self, project: Project) -> Result<Project, DomainError> {
        let mut conn = self.lock_conn()?;
        let row = ProjectRow {
            id: project.id.clone(),
            name: project.name.clone(),
            repo_root: project.repo_root.clone(),
            created_at: project.created_at.clone(),
            updated_at: project.updated_at.clone(),
        };
        diesel::insert_into(v2_projects::table)
            .values(&row)
            .on_conflict(v2_projects::id)
            .do_update()
            .set((
                v2_projects::name.eq(&row.name),
                v2_projects::repo_root.eq(&row.repo_root),
                v2_projects::updated_at.eq(&row.updated_at),
            ))
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("upsert project: {e}")))?;
        Ok(project)
    }

    fn get_project(&self, project_id: &str) -> Result<Option<Project>, DomainError> {
        let mut conn = self.lock_conn()?;
        let row = v2_projects::table
            .filter(v2_projects::id.eq(project_id))
            .select(ProjectRow::as_select())
            .first::<ProjectRow>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("get project: {e}")))?;
        Ok(row.map(Project::from))
    }

    fn list_projects(&self) -> Result<Vec<Project>, DomainError> {
        let mut conn = self.lock_conn()?;
        let rows = v2_projects::table
            .order((v2_projects::updated_at.desc(), v2_projects::id.asc()))
            .select(ProjectRow::as_select())
            .load::<ProjectRow>(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("list projects: {e}")))?;
        Ok(rows.into_iter().map(Project::from).collect())
    }

    fn upsert_session(&self, session: Session) -> Result<Session, DomainError> {
        let mut conn = self.lock_conn()?;
        let exists = v2_projects::table
            .filter(v2_projects::id.eq(&session.project_id))
            .select(v2_projects::id)
            .first::<String>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("check project: {e}")))?;
        if exists.is_none() {
            return Err(DomainError::NotFound {
                entity: "project",
                id: session.project_id,
            });
        }

        let row = SessionRow {
            id: session.id.clone(),
            project_id: session.project_id.clone(),
            name: session.name.clone(),
            active_task_id: session.active_task_id.clone(),
            status: session.status.as_str().to_string(),
            last_seen_at: session.last_seen_at.clone(),
            created_at: session.created_at.clone(),
            updated_at: session.updated_at.clone(),
        };
        diesel::insert_into(v2_sessions::table)
            .values(&row)
            .on_conflict(v2_sessions::id)
            .do_update()
            .set((
                v2_sessions::name.eq(&row.name),
                v2_sessions::active_task_id.eq(&row.active_task_id),
                v2_sessions::status.eq(&row.status),
                v2_sessions::last_seen_at.eq(&row.last_seen_at),
                v2_sessions::updated_at.eq(&row.updated_at),
            ))
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("upsert session: {e}")))?;
        Ok(session)
    }

    fn get_session(&self, session_id: &str) -> Result<Option<Session>, DomainError> {
        let mut conn = self.lock_conn()?;
        let row = v2_sessions::table
            .filter(v2_sessions::id.eq(session_id))
            .select(SessionRow::as_select())
            .first::<SessionRow>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("get session: {e}")))?;
        row.map(Session::try_from).transpose()
    }

    fn list_sessions_by_project(&self, project_id: &str) -> Result<Vec<Session>, DomainError> {
        let mut conn = self.lock_conn()?;
        let rows = v2_sessions::table
            .filter(v2_sessions::project_id.eq(project_id))
            .order((v2_sessions::updated_at.desc(), v2_sessions::id.asc()))
            .select(SessionRow::as_select())
            .load::<SessionRow>(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("list sessions: {e}")))?;
        rows.into_iter().map(Session::try_from).collect()
    }

    fn upsert_task(&self, mut task: Task) -> Result<Task, DomainError> {
        let mut conn = self.lock_conn()?;
        let exists = v2_projects::table
            .filter(v2_projects::id.eq(&task.project_id))
            .select(v2_projects::id)
            .first::<String>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("check project: {e}")))?;
        if exists.is_none() {
            return Err(DomainError::NotFound {
                entity: "project",
                id: task.project_id,
            });
        }

        let questions_json = serde_json::to_string(&task.questions)
            .map_err(|e| DomainError::Storage(format!("serialize questions: {e}")))?;
        let sections_json = serde_json::to_string(&task.sections)
            .map_err(|e| DomainError::Storage(format!("serialize sections: {e}")))?;
        let summary_json = serde_json::to_string(&task.summary)
            .map_err(|e| DomainError::Storage(format!("serialize summary: {e}")))?;

        let row = TaskRow {
            id: task.id.clone(),
            project_id: task.project_id.clone(),
            title: task.title.clone(),
            status: task.status.as_str().to_string(),
            hide_answered: i32::from(task.hide_answered),
            questions_json,
            sections_json,
            summary_json,
            created_at: task.created_at.clone(),
            updated_at: task.updated_at.clone(),
        };
        diesel::insert_into(v2_tasks::table)
            .values(&row)
            .on_conflict(v2_tasks::id)
            .do_update()
            .set((
                v2_tasks::title.eq(&row.title),
                v2_tasks::status.eq(&row.status),
                v2_tasks::hide_answered.eq(&row.hide_answered),
                v2_tasks::questions_json.eq(&row.questions_json),
                v2_tasks::sections_json.eq(&row.sections_json),
                v2_tasks::summary_json.eq(&row.summary_json),
                v2_tasks::updated_at.eq(&row.updated_at),
            ))
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("upsert task: {e}")))?;
        task.checkpoints = load_checkpoints_on(&mut conn, &task.id)?;
        Ok(task)
    }

    fn get_task(&self, task_id: &str) -> Result<Option<Task>, DomainError> {
        let mut conn = self.lock_conn()?;
        let row = v2_tasks::table
            .filter(v2_tasks::id.eq(task_id))
            .select(TaskRow::as_select())
            .first::<TaskRow>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("get task: {e}")))?;
        match row {
            Some(r) => {
                let checkpoints = load_checkpoints_on(&mut conn, &r.id)?;
                Ok(Some(task_from_row(r, checkpoints)?))
            }
            None => Ok(None),
        }
    }

    fn list_tasks_by_project(&self, project_id: &str) -> Result<Vec<Task>, DomainError> {
        let mut conn = self.lock_conn()?;
        let rows = v2_tasks::table
            .filter(v2_tasks::project_id.eq(project_id))
            .order((v2_tasks::updated_at.desc(), v2_tasks::id.asc()))
            .select(TaskRow::as_select())
            .load::<TaskRow>(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("list tasks: {e}")))?;
        let mut tasks = Vec::with_capacity(rows.len());
        for r in rows {
            let checkpoints = load_checkpoints_on(&mut conn, &r.id)?;
            tasks.push(task_from_row(r, checkpoints)?);
        }
        Ok(tasks)
    }

    fn append_checkpoint(
        &self,
        task_id: &str,
        kind: &str,
        summary: &str,
        snapshot: Option<TaskSnapshot>,
    ) -> Result<TaskCheckpoint, DomainError> {
        let mut conn = self.lock_conn()?;
        let exists = v2_tasks::table
            .filter(v2_tasks::id.eq(task_id))
            .select(v2_tasks::id)
            .first::<String>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("check task: {e}")))?;
        if exists.is_none() {
            return Err(DomainError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        }

        let max_seq: Option<i32> = v2_task_checkpoints::table
            .filter(v2_task_checkpoints::task_id.eq(task_id))
            .select(diesel::dsl::max(v2_task_checkpoints::seq))
            .first(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("max checkpoint seq: {e}")))?;
        let next_seq = max_seq.unwrap_or(0) + 1;
        let created_at = Utc::now().to_rfc3339();
        let snapshot_json = snapshot
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| DomainError::Storage(format!("serialize snapshot: {e}")))?;

        let new_row = NewCheckpointRow {
            task_id,
            seq: next_seq,
            kind,
            summary,
            created_at: &created_at,
            snapshot_json,
        };
        diesel::insert_into(v2_task_checkpoints::table)
            .values(&new_row)
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("insert checkpoint: {e}")))?;

        Ok(TaskCheckpoint {
            seq: next_seq,
            kind: kind.to_string(),
            summary: summary.to_string(),
            created_at,
            snapshot,
        })
    }

    fn list_checkpoints(&self, task_id: &str) -> Result<Vec<TaskCheckpoint>, DomainError> {
        let mut conn = self.lock_conn()?;
        load_checkpoints_on(&mut conn, task_id)
    }

    fn upsert_todo(&self, todo: TodoItem) -> Result<TodoItem, DomainError> {
        let mut conn = self.lock_conn()?;
        let project_exists = v2_projects::table
            .filter(v2_projects::id.eq(&todo.project_id))
            .select(v2_projects::id)
            .first::<String>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("check project: {e}")))?;
        if project_exists.is_none() {
            return Err(DomainError::NotFound {
                entity: "project",
                id: todo.project_id,
            });
        }
        let task_exists = v2_tasks::table
            .filter(v2_tasks::id.eq(&todo.task_id))
            .select(v2_tasks::id)
            .first::<String>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("check task: {e}")))?;
        if task_exists.is_none() {
            return Err(DomainError::NotFound {
                entity: "task",
                id: todo.task_id,
            });
        }

        let row = todo_to_row(&todo)?;
        diesel::insert_into(v2_todos::table)
            .values(&row)
            .on_conflict(v2_todos::id)
            .do_update()
            .set(&row)
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("upsert todo: {e}")))?;
        Ok(todo)
    }

    fn get_todo(&self, todo_id: &str) -> Result<Option<TodoItem>, DomainError> {
        let mut conn = self.lock_conn()?;
        let row = v2_todos::table
            .filter(v2_todos::id.eq(todo_id))
            .select(TodoRow::as_select())
            .first::<TodoRow>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("get todo: {e}")))?;
        row.map(todo_from_row).transpose()
    }

    fn delete_todo(&self, todo_id: &str) -> Result<bool, DomainError> {
        let mut conn = self.lock_conn()?;
        let deleted = diesel::delete(v2_todos::table.filter(v2_todos::id.eq(todo_id)))
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("delete todo: {e}")))?;
        Ok(deleted > 0)
    }

    fn list_todos_by_task(&self, task_id: &str) -> Result<Vec<TodoItem>, DomainError> {
        let mut conn = self.lock_conn()?;
        let rows = v2_todos::table
            .filter(v2_todos::task_id.eq(task_id))
            .order((v2_todos::created_at.asc(), v2_todos::id.asc()))
            .select(TodoRow::as_select())
            .load::<TodoRow>(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("list todos by task: {e}")))?;
        rows.into_iter().map(todo_from_row).collect()
    }

    fn list_todos_by_project(&self, project_id: &str) -> Result<Vec<TodoItem>, DomainError> {
        let mut conn = self.lock_conn()?;
        let rows = v2_todos::table
            .filter(v2_todos::project_id.eq(project_id))
            .order((v2_todos::created_at.asc(), v2_todos::id.asc()))
            .select(TodoRow::as_select())
            .load::<TodoRow>(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("list todos by project: {e}")))?;
        rows.into_iter().map(todo_from_row).collect()
    }

    fn get_sync_cursor(
        &self,
        project_id: &str,
        provider: &str,
    ) -> Result<Option<SyncCursor>, DomainError> {
        let mut conn = self.lock_conn()?;
        let row = v2_sync_cursors::table
            .filter(
                v2_sync_cursors::project_id
                    .eq(project_id)
                    .and(v2_sync_cursors::provider.eq(provider)),
            )
            .select(SyncCursorRow::as_select())
            .first::<SyncCursorRow>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("get sync cursor: {e}")))?;
        Ok(row.map(|r| SyncCursor {
            project_id: r.project_id,
            provider: r.provider,
            cursor: r.cursor,
            updated_at: r.updated_at,
        }))
    }

    fn upsert_sync_cursor(&self, cursor: SyncCursor) -> Result<SyncCursor, DomainError> {
        let mut conn = self.lock_conn()?;
        let project_exists = v2_projects::table
            .filter(v2_projects::id.eq(&cursor.project_id))
            .select(v2_projects::id)
            .first::<String>(&mut *conn)
            .optional()
            .map_err(|e| DomainError::Storage(format!("check project: {e}")))?;
        if project_exists.is_none() {
            return Err(DomainError::NotFound {
                entity: "project",
                id: cursor.project_id,
            });
        }
        let row = SyncCursorRow {
            project_id: cursor.project_id.clone(),
            provider: cursor.provider.clone(),
            cursor: cursor.cursor.clone(),
            updated_at: cursor.updated_at.clone(),
        };
        diesel::insert_into(v2_sync_cursors::table)
            .values(&row)
            .on_conflict((v2_sync_cursors::project_id, v2_sync_cursors::provider))
            .do_update()
            .set((
                v2_sync_cursors::cursor.eq(&row.cursor),
                v2_sync_cursors::updated_at.eq(&row.updated_at),
            ))
            .execute(&mut *conn)
            .map_err(|e| DomainError::Storage(format!("upsert sync cursor: {e}")))?;
        Ok(cursor)
    }
}
