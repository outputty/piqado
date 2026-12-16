use std::sync::Arc;

use crate::domain::question::{AnswerBy, AskInput, Question};
use crate::domain::{DomainError, DomainEvent, Session, Task};
use crate::ports::{EventBus, Storage};

#[derive(Clone)]
pub struct QuestionService {
    storage: Arc<dyn Storage>,
    events: Arc<dyn EventBus>,
}

impl QuestionService {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self { storage, events }
    }

    pub fn ask(
        &self,
        session_id: &str,
        task_id: &str,
        input: AskInput,
    ) -> Result<Question, DomainError> {
        let (session, mut task) = self.load_writable_task(session_id, task_id)?;
        let mut board = task.to_board();
        let created = board.ask(input)?.clone();
        task.apply_board(&board);
        let saved = self.storage.upsert_task(task)?;

        self.events.publish(
            &saved.project_id,
            Some(&session.id),
            Some(&saved.id),
            DomainEvent::QuestionAsked {
                project_id: saved.project_id.clone(),
                task_id: saved.id.clone(),
                code: created.code.clone(),
            },
        );
        Ok(created)
    }

    pub fn answer(
        &self,
        session_id: &str,
        task_id: &str,
        code: &str,
        answer: &str,
        notes: Option<&str>,
        by: AnswerBy,
    ) -> Result<Question, DomainError> {
        let (session, mut task) = self.load_writable_task(session_id, task_id)?;
        let mut board = task.to_board();
        board.finalize(code, answer, notes, by)?;
        let updated = board.get(code)?.clone();
        task.apply_board(&board);
        let saved = self.storage.upsert_task(task)?;

        self.events.publish(
            &saved.project_id,
            Some(&session.id),
            Some(&saved.id),
            DomainEvent::QuestionAnswered {
                project_id: saved.project_id.clone(),
                task_id: saved.id.clone(),
                code: updated.code.clone(),
                answer: updated.answer.clone().unwrap_or_default(),
                status: updated.status,
            },
        );
        Ok(updated)
    }

    pub fn drop_question(
        &self,
        session_id: &str,
        task_id: &str,
        code: &str,
        why: &str,
    ) -> Result<(), DomainError> {
        let (session, mut task) = self.load_writable_task(session_id, task_id)?;
        let mut board = task.to_board();
        board.drop_question(code, why)?;
        task.apply_board(&board);
        let saved = self.storage.upsert_task(task)?;

        self.events.publish(
            &saved.project_id,
            Some(&session.id),
            Some(&saved.id),
            DomainEvent::QuestionDropped {
                project_id: saved.project_id.clone(),
                task_id: saved.id.clone(),
                code: code.to_string(),
            },
        );
        Ok(())
    }

    /// Read-only listing of a task's questions (always succeeds, even for read-only sessions).
    pub fn list(&self, task_id: &str) -> Result<Vec<Question>, DomainError> {
        let task = self
            .storage
            .get_task(task_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            })?;
        Ok(task.questions)
    }

    fn load_writable_task(
        &self,
        session_id: &str,
        task_id: &str,
    ) -> Result<(Session, Task), DomainError> {
        let session =
            self.storage
                .get_session(session_id)?
                .ok_or_else(|| DomainError::NotFound {
                    entity: "session",
                    id: session_id.to_string(),
                })?;
        session.require_writable()?;

        let task = self
            .storage
            .get_task(task_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            })?;
        if task.project_id != session.project_id {
            return Err(DomainError::Conflict(format!(
                "task '{}' belongs to project '{}', not session project '{}'",
                task.id, task.project_id, session.project_id
            )));
        }
        Ok((session, task))
    }
}
