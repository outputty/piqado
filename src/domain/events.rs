use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::domain::question::QuestionStatus;
use crate::domain::session::SessionStatus;
use crate::domain::task::TaskStatus;

/// Subscription filter for scoped SSE / event bus delivery.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventScope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

impl EventScope {
    pub fn matches(&self, envelope: &EventEnvelope) -> bool {
        if let Some(ref pid) = self.project_id {
            if envelope.project_id != *pid {
                return false;
            }
        }
        if let Some(ref sid) = self.session_id {
            if envelope.session_id.as_deref() != Some(sid.as_str()) {
                return false;
            }
        }
        if let Some(ref tid) = self.task_id {
            if envelope.task_id.as_deref() != Some(tid.as_str()) {
                return false;
            }
        }
        true
    }
}

/// Result of replaying events after a client's `Last-Event-ID` cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayResult {
    Events(Vec<EventEnvelope>),
    ResyncRequired {
        oldest_available_seq: u64,
        latest_seq: u64,
    },
}

/// Typed domain delta events emitted by application services.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DomainEvent {
    ProjectUpserted {
        project_id: String,
        name: String,
    },
    SessionAttached {
        project_id: String,
        session_id: String,
    },
    SessionDetached {
        project_id: String,
        session_id: String,
    },
    SessionStatusChanged {
        project_id: String,
        session_id: String,
        status: SessionStatus,
    },
    SessionActiveTaskChanged {
        project_id: String,
        session_id: String,
        task_id: Option<String>,
    },
    TaskCreated {
        project_id: String,
        task_id: String,
        title: String,
    },
    TaskUpdated {
        project_id: String,
        task_id: String,
        status: TaskStatus,
    },
    TodoUpserted {
        project_id: String,
        task_id: String,
        todo_id: String,
        title: String,
        status: String,
        #[serde(default)]
        steered_by_user: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
    },
    TodoDeleted {
        project_id: String,
        task_id: String,
        todo_id: String,
    },
    QuestionAsked {
        project_id: String,
        task_id: String,
        code: String,
    },
    QuestionAnswered {
        project_id: String,
        task_id: String,
        code: String,
        answer: String,
        status: QuestionStatus,
    },
    QuestionDropped {
        project_id: String,
        task_id: String,
        code: String,
    },
    DiscussionMessageAdded {
        project_id: String,
        task_id: String,
        from: String,
        text: String,
    },
    SummaryUpdated {
        project_id: String,
        task_id: String,
    },
    CheckpointRecorded {
        project_id: String,
        task_id: String,
        seq: i32,
        kind: String,
    },
}

impl DomainEvent {
    /// Canonical SSE `event:` name for this typed delta.
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::ProjectUpserted { .. } => "project.upserted",
            Self::SessionAttached { .. } => "session.attached",
            Self::SessionDetached { .. } => "session.detached",
            Self::SessionStatusChanged { .. } => "session.state",
            Self::SessionActiveTaskChanged { .. } => "session.active_task",
            Self::TaskCreated { .. } | Self::TaskUpdated { .. } => "task.upserted",
            Self::TodoUpserted { .. } => "todo.upserted",
            Self::TodoDeleted { .. } => "todo.deleted",
            Self::QuestionAsked { .. } => "question.upserted",
            Self::QuestionAnswered { .. } => "question.answered",
            Self::QuestionDropped { .. } => "question.dropped",
            Self::DiscussionMessageAdded { .. } => "discussion.message",
            Self::SummaryUpdated { .. } => "summary.updated",
            Self::CheckpointRecorded { .. } => "checkpoint.added",
        }
    }
}

/// Sequenced event wrapper delivered over `ports::EventBus` and SSE.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub seq: u64,
    pub occurred_at: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub event: DomainEvent,
}

impl EventEnvelope {
    pub fn new(
        seq: u64,
        project_id: impl Into<String>,
        session_id: Option<String>,
        task_id: Option<String>,
        event: DomainEvent,
    ) -> Self {
        Self {
            seq,
            occurred_at: Utc::now().to_rfc3339(),
            project_id: project_id.into(),
            session_id,
            task_id,
            event,
        }
    }

    pub fn event_name(&self) -> &'static str {
        self.event.event_name()
    }
}
