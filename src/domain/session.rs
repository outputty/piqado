use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::domain::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Live,
    ReadOnly,
}

impl SessionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::ReadOnly => "readonly",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DomainError> {
        match s {
            "live" => Ok(Self::Live),
            "readonly" => Ok(Self::ReadOnly),
            other => Err(DomainError::Validation(format!(
                "invalid session status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_task_id: Option<String>,
    pub status: SessionStatus,
    pub last_seen_at: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Session {
    pub fn new(
        id: impl Into<String>,
        project_id: impl Into<String>,
        name: Option<String>,
    ) -> Result<Self, DomainError> {
        let id = id.into();
        let project_id = project_id.into();
        if id.trim().is_empty() {
            return Err(DomainError::Validation(
                "session id must not be empty".to_string(),
            ));
        }
        if project_id.trim().is_empty() {
            return Err(DomainError::Validation(
                "session project_id must not be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        Ok(Self {
            id: id.trim().to_string(),
            project_id: project_id.trim().to_string(),
            name: name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()),
            active_task_id: None,
            status: SessionStatus::Live,
            last_seen_at: now.clone(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn is_writable(&self) -> bool {
        self.status == SessionStatus::Live
    }

    pub fn require_writable(&self) -> Result<(), DomainError> {
        if self.is_writable() {
            Ok(())
        } else {
            Err(DomainError::ReadOnlySession {
                session_id: self.id.clone(),
            })
        }
    }

    pub fn mark_live(&mut self) {
        let now = Utc::now().to_rfc3339();
        self.status = SessionStatus::Live;
        self.last_seen_at = now.clone();
        self.updated_at = now;
    }

    pub fn mark_readonly(&mut self) {
        let now = Utc::now().to_rfc3339();
        self.status = SessionStatus::ReadOnly;
        self.updated_at = now;
    }

    pub fn touch(&mut self) {
        let now = Utc::now().to_rfc3339();
        self.last_seen_at = now.clone();
        self.updated_at = now;
    }
}
