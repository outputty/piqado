use std::sync::Arc;

use chrono::Utc;

use crate::domain::question::TicketSummary;
use crate::domain::{DomainError, DomainEvent, Task, TaskCheckpoint, TaskStatus};
use crate::ports::{EventBus, Storage};

#[derive(Clone)]
pub struct TaskService {
    storage: Arc<dyn Storage>,
    events: Arc<dyn EventBus>,
}

impl TaskService {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self { storage, events }
    }

    pub fn create(
        &self,
        project_id: &str,
        task_id: &str,
        title: &str,
    ) -> Result<Task, DomainError> {
        let project =
            self.storage
                .get_project(project_id)?
                .ok_or_else(|| DomainError::NotFound {
                    entity: "project",
                    id: project_id.to_string(),
                })?;

        if self.storage.get_task(task_id)?.is_some() {
            return Err(DomainError::Conflict(format!(
                "task '{task_id}' already exists"
            )));
        }

        let task = Task::new(task_id, &project.id, title)?;
        let saved = self.storage.upsert_task(task)?;
        self.events.publish(
            &saved.project_id,
            None,
            Some(&saved.id),
            DomainEvent::TaskCreated {
                project_id: saved.project_id.clone(),
                task_id: saved.id.clone(),
                title: saved.title.clone(),
            },
        );
        Ok(saved)
    }

    pub fn get(&self, task_id: &str) -> Result<Task, DomainError> {
        let mut task = self
            .storage
            .get_task(task_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            })?;
        task.checkpoints = self.storage.list_checkpoints(task_id)?;
        Ok(task)
    }

    pub fn list_by_project(&self, project_id: &str) -> Result<Vec<Task>, DomainError> {
        let mut tasks = self.storage.list_tasks_by_project(project_id)?;
        for task in &mut tasks {
            task.checkpoints = self.storage.list_checkpoints(&task.id)?;
        }
        Ok(tasks)
    }

    pub fn update_status(
        &self,
        session_id: &str,
        task_id: &str,
        status: TaskStatus,
    ) -> Result<Task, DomainError> {
        let session = self.require_writable_session(session_id)?;
        let mut task = self.get(task_id)?;
        if task.project_id != session.project_id {
            return Err(DomainError::Conflict(format!(
                "task '{}' belongs to project '{}', not session project '{}'",
                task.id, task.project_id, session.project_id
            )));
        }

        task.status = status;
        task.updated_at = Utc::now().to_rfc3339();
        let saved = self.storage.upsert_task(task)?;
        self.events.publish(
            &saved.project_id,
            Some(&session.id),
            Some(&saved.id),
            DomainEvent::TaskUpdated {
                project_id: saved.project_id.clone(),
                task_id: saved.id.clone(),
                status,
            },
        );
        Ok(saved)
    }

    pub fn update_summary(
        &self,
        session_id: &str,
        task_id: &str,
        tickets: Vec<TicketSummary>,
        after: Option<String>,
    ) -> Result<Task, DomainError> {
        let session = self.require_writable_session(session_id)?;
        let mut task = self.get(task_id)?;
        if task.project_id != session.project_id {
            return Err(DomainError::Conflict(format!(
                "task '{}' belongs to project '{}', not session project '{}'",
                task.id, task.project_id, session.project_id
            )));
        }

        let mut board = task.to_board();
        board.write_summary(tickets, after);
        task.apply_board(&board);
        let saved = self.storage.upsert_task(task)?;
        self.events.publish(
            &saved.project_id,
            Some(&session.id),
            Some(&saved.id),
            DomainEvent::SummaryUpdated {
                project_id: saved.project_id.clone(),
                task_id: saved.id.clone(),
            },
        );
        Ok(saved)
    }

    pub fn record_checkpoint(
        &self,
        session_id: &str,
        task_id: &str,
        kind: &str,
        summary: &str,
    ) -> Result<TaskCheckpoint, DomainError> {
        let session = self.require_writable_session(session_id)?;
        let task = self.get(task_id)?;
        if task.project_id != session.project_id {
            return Err(DomainError::Conflict(format!(
                "task '{}' belongs to project '{}', not session project '{}'",
                task.id, task.project_id, session.project_id
            )));
        }

        let cp = self
            .storage
            .append_checkpoint(&task.id, kind, summary, Some(task.snapshot()))?;
        self.events.publish(
            &task.project_id,
            Some(&session.id),
            Some(&task.id),
            DomainEvent::CheckpointRecorded {
                project_id: task.project_id.clone(),
                task_id: task.id.clone(),
                seq: cp.seq,
                kind: cp.kind.clone(),
            },
        );
        Ok(cp)
    }

    fn require_writable_session(
        &self,
        session_id: &str,
    ) -> Result<crate::domain::Session, DomainError> {
        let session =
            self.storage
                .get_session(session_id)?
                .ok_or_else(|| DomainError::NotFound {
                    entity: "session",
                    id: session_id.to_string(),
                })?;
        session.require_writable()?;
        Ok(session)
    }
}
