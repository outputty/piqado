use chrono::Utc;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::domain::DomainError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TodoKind {
    Ticket,
    Layer,
    #[default]
    Step,
    Plan,
    Review,
    Fix,
    Research,
    Ruling,
}

impl TodoKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::Layer => "layer",
            Self::Step => "step",
            Self::Plan => "plan",
            Self::Review => "review",
            Self::Fix => "fix",
            Self::Research => "research",
            Self::Ruling => "ruling",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DomainError> {
        match s {
            "ticket" => Ok(Self::Ticket),
            "layer" => Ok(Self::Layer),
            "step" => Ok(Self::Step),
            "plan" => Ok(Self::Plan),
            "review" => Ok(Self::Review),
            "fix" => Ok(Self::Fix),
            "research" => Ok(Self::Research),
            "ruling" => Ok(Self::Ruling),
            other => Err(DomainError::Validation(format!(
                "invalid todo kind '{other}'"
            ))),
        }
    }

    pub fn is_runtime_step(&self) -> bool {
        matches!(self, Self::Step | Self::Review | Self::Fix)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
    Blocked,
    Cancelled,
}

impl TodoStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DomainError> {
        match s {
            "pending" => Ok(Self::Pending),
            "in_progress" => Ok(Self::InProgress),
            "completed" => Ok(Self::Completed),
            "blocked" => Ok(Self::Blocked),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(DomainError::Validation(format!(
                "invalid todo status '{other}'"
            ))),
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    #[default]
    LocalOnly,
    Synced,
    PendingPush,
    Conflict,
}

impl SyncState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LocalOnly => "local_only",
            Self::Synced => "synced",
            Self::PendingPush => "pending_push",
            Self::Conflict => "conflict",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DomainError> {
        match s {
            "local_only" => Ok(Self::LocalOnly),
            "synced" => Ok(Self::Synced),
            "pending_push" => Ok(Self::PendingPush),
            "conflict" => Ok(Self::Conflict),
            other => Err(DomainError::Validation(format!(
                "invalid sync state '{other}'"
            ))),
        }
    }
}

/// Provider-agnostic external tracker link metadata attached to a `TodoItem`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalLink {
    pub provider: String,
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default)]
    pub sync_state: SyncState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
}

/// A native hierarchical todo / issue item owned by a `Task` (and `Project`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub project_id: String,
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub kind: TodoKind,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_form: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default)]
    pub steered_by_user: bool,
    pub status: TodoStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_example: Option<String>,
    #[serde(default)]
    pub blocked_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<ExternalLink>,
    pub created_at: String,
    pub updated_at: String,
}

impl TodoItem {
    pub fn new(
        id: impl Into<String>,
        project_id: impl Into<String>,
        task_id: impl Into<String>,
        kind: TodoKind,
        subject: impl Into<String>,
    ) -> Result<Self, DomainError> {
        let id = id.into();
        let project_id = project_id.into();
        let task_id = task_id.into();
        let subject = subject.into();
        if id.trim().is_empty() {
            return Err(DomainError::Validation(
                "todo id must not be empty".to_string(),
            ));
        }
        if project_id.trim().is_empty() {
            return Err(DomainError::Validation(
                "todo project_id must not be empty".to_string(),
            ));
        }
        if task_id.trim().is_empty() {
            return Err(DomainError::Validation(
                "todo task_id must not be empty".to_string(),
            ));
        }
        if subject.trim().is_empty() {
            return Err(DomainError::Validation(
                "todo subject must not be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        Ok(Self {
            id: id.trim().to_string(),
            project_id: project_id.trim().to_string(),
            task_id: task_id.trim().to_string(),
            parent_id: None,
            kind,
            subject: subject.trim().to_string(),
            description: None,
            active_form: None,
            owner: None,
            steered_by_user: false,
            status: TodoStatus::Pending,
            plan: None,
            summary: None,
            code_example: None,
            blocked_by: Vec::new(),
            blocked_reason: None,
            pr_url: None,
            metadata: None,
            external: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoFilter {
    #[default]
    All,
    Active,
    Unblocked,
    Blocked,
    Completed,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CreateTodoInput {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default = "default_todo_kind")]
    pub kind: TodoKind,
    pub subject: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub active_form: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub status: Option<TodoStatus>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub code_example: Option<String>,
    #[serde(default)]
    pub blocked_by: Vec<String>,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub external: Option<ExternalLink>,
    #[serde(default)]
    pub subtasks: Vec<CreateTodoInput>,
    #[serde(default)]
    pub steps: Vec<CreateTodoInput>,
}

fn default_todo_kind() -> TodoKind {
    TodoKind::Step
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct UpdateTodoInput {
    #[serde(default)]
    pub parent_id: Option<Option<String>>,
    #[serde(default)]
    pub kind: Option<TodoKind>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub active_form: Option<Option<String>>,
    #[serde(default)]
    pub owner: Option<Option<String>>,
    #[serde(default)]
    pub steered_by_user: Option<bool>,
    #[serde(default)]
    pub status: Option<TodoStatus>,
    #[serde(default)]
    pub plan: Option<Option<String>>,
    #[serde(default)]
    pub summary: Option<Option<String>>,
    #[serde(default)]
    pub code_example: Option<Option<String>>,
    #[serde(default)]
    pub add_blocked_by: Vec<String>,
    #[serde(default)]
    pub remove_blocked_by: Vec<String>,
    #[serde(default)]
    pub blocked_reason: Option<Option<String>>,
    #[serde(default)]
    pub pr_url: Option<Option<String>>,
    #[serde(default)]
    pub metadata: Option<Option<serde_json::Value>>,
    #[serde(default)]
    pub complete_children: bool,
}

/// Persistent sync cursor per `(project_id, provider)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCursor {
    pub project_id: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    pub updated_at: String,
}

/// Provider-agnostic record returned by `SyncProvider::pull`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTodoRecord {
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// Target local task id; falls back to the sync run's default task if omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_external_id: Option<String>,
    #[serde(default = "default_remote_kind")]
    pub kind: TodoKind,
    pub subject: String,
    #[serde(default = "default_remote_status")]
    pub status: TodoStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
}

fn default_remote_kind() -> TodoKind {
    TodoKind::Ticket
}

fn default_remote_status() -> TodoStatus {
    TodoStatus::Pending
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPullResult {
    pub items: Vec<RemoteTodoRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRunReport {
    pub provider: String,
    pub project_id: String,
    pub pulled: usize,
    pub pushed: usize,
    pub conflicts: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("etag conflict for external item '{external_id}' (local={local_etag:?}, remote={remote_etag:?})")]
    Conflict {
        external_id: String,
        local_etag: Option<String>,
        remote_etag: Option<String>,
    },

    #[error("sync provider '{0}' not registered")]
    ProviderNotFound(String),

    #[error("sync provider error: {0}")]
    Provider(String),

    #[error(transparent)]
    Domain(#[from] DomainError),
}
