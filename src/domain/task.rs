use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::domain::question::{Question, QuestionBoard, Section, Summary};
use crate::domain::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Active,
    Completed,
    Archived,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DomainError> {
        match s {
            "active" => Ok(Self::Active),
            "completed" => Ok(Self::Completed),
            "archived" => Ok(Self::Archived),
            other => Err(DomainError::Validation(format!(
                "invalid task status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSnapshot {
    pub questions: Vec<Question>,
    pub sections: Vec<Section>,
    pub summary: Summary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCheckpoint {
    pub seq: i32,
    pub kind: String,
    pub summary: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<TaskSnapshot>,
}

/// A project task owning its Q&A board, summary, discussion sections, and checkpoints.
///
/// Sessions point to a task via `active_task_id`; follow-up sessions activating the same
/// task inherit its full Q&A, summary, discussion, and checkpoint history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub status: TaskStatus,
    #[serde(default)]
    pub hide_answered: bool,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub summary: Summary,
    #[serde(default)]
    pub checkpoints: Vec<TaskCheckpoint>,
    pub created_at: String,
    pub updated_at: String,
}

impl Task {
    pub fn new(
        id: impl Into<String>,
        project_id: impl Into<String>,
        title: impl Into<String>,
    ) -> Result<Self, DomainError> {
        let id = id.into();
        let project_id = project_id.into();
        let title = title.into();
        if id.trim().is_empty() {
            return Err(DomainError::Validation(
                "task id must not be empty".to_string(),
            ));
        }
        if project_id.trim().is_empty() {
            return Err(DomainError::Validation(
                "task project_id must not be empty".to_string(),
            ));
        }
        if title.trim().is_empty() {
            return Err(DomainError::Validation(
                "task title must not be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        Ok(Self {
            id: id.trim().to_string(),
            project_id: project_id.trim().to_string(),
            title: title.trim().to_string(),
            status: TaskStatus::Active,
            hide_answered: false,
            questions: Vec::new(),
            sections: Vec::new(),
            summary: Summary::default(),
            checkpoints: Vec::new(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn to_board(&self) -> QuestionBoard {
        QuestionBoard::from_snapshot(
            self.questions.clone(),
            self.sections.clone(),
            self.summary.clone(),
        )
    }

    pub fn apply_board(&mut self, board: &QuestionBoard) {
        self.questions = board.snapshot();
        self.sections = board.section_snapshot();
        self.summary = board.summary_snapshot();
        self.updated_at = Utc::now().to_rfc3339();
    }

    pub fn snapshot(&self) -> TaskSnapshot {
        TaskSnapshot {
            questions: self.questions.clone(),
            sections: self.sections.clone(),
            summary: self.summary.clone(),
        }
    }
}
