use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::domain::session::SessionStatus;
use crate::domain::task::TaskStatus;

/// Typed domain events emitted by application services.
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
    QuestionAsked {
        project_id: String,
        task_id: String,
        code: String,
    },
    QuestionAnswered {
        project_id: String,
        task_id: String,
        code: String,
    },
    QuestionDropped {
        project_id: String,
        task_id: String,
        code: String,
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

/// Sequenced event wrapper delivered over `ports::EventBus`.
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
}
