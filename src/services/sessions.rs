use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::AbortHandle;

use crate::domain::{DomainError, DomainEvent, Session, SessionStatus};
use crate::ports::{EventBus, Storage};

/// Default disconnect grace window before a session transitions to `readonly`.
pub const DEFAULT_GRACE_PERIOD: Duration = Duration::from_secs(5);

#[derive(Default)]
struct ConnectionEntry {
    generation: u64,
    pending_readonly: Option<AbortHandle>,
}

/// Manages session attachment, live connection liveness, disconnect grace window,
/// read-only transitions, and active task pointer updates.
#[derive(Clone)]
pub struct SessionService {
    storage: Arc<dyn Storage>,
    events: Arc<dyn EventBus>,
    grace_period: Duration,
    connections: Arc<Mutex<HashMap<String, ConnectionEntry>>>,
}

impl SessionService {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self::with_grace_period(storage, events, DEFAULT_GRACE_PERIOD)
    }

    pub fn with_grace_period(
        storage: Arc<dyn Storage>,
        events: Arc<dyn EventBus>,
        grace_period: Duration,
    ) -> Self {
        Self {
            storage,
            events,
            grace_period,
            connections: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn grace_period(&self) -> Duration {
        self.grace_period
    }

    /// Attach or reconnect a live session to a project.
    /// Cancels any pending disconnect grace timer so brief reconnects stay `live`.
    pub fn attach(
        &self,
        project_id: &str,
        session_id: &str,
        name: Option<String>,
    ) -> Result<Session, DomainError> {
        let project =
            self.storage
                .get_project(project_id)?
                .ok_or_else(|| DomainError::NotFound {
                    entity: "project",
                    id: project_id.to_string(),
                })?;

        self.bump_generation_and_cancel_timer(session_id)?;

        let (mut session, status_changed) = match self.storage.get_session(session_id)? {
            Some(mut existing) => {
                if existing.project_id != project.id {
                    return Err(DomainError::Conflict(format!(
                        "session '{}' belongs to project '{}', not '{}'",
                        session_id, existing.project_id, project.id
                    )));
                }
                let was_readonly = existing.status != SessionStatus::Live;
                if let Some(new_name) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
                {
                    existing.name = Some(new_name);
                }
                existing.mark_live();
                (existing, was_readonly)
            }
            None => (Session::new(session_id, &project.id, name)?, true),
        };

        session = self.storage.upsert_session(session)?;

        self.events.publish(
            &session.project_id,
            Some(&session.id),
            session.active_task_id.as_deref(),
            DomainEvent::SessionAttached {
                project_id: session.project_id.clone(),
                session_id: session.id.clone(),
            },
        );
        if status_changed {
            self.events.publish(
                &session.project_id,
                Some(&session.id),
                session.active_task_id.as_deref(),
                DomainEvent::SessionStatusChanged {
                    project_id: session.project_id.clone(),
                    session_id: session.id.clone(),
                    status: SessionStatus::Live,
                },
            );
        }

        Ok(session)
    }

    /// Record a live heartbeat for an attached session, cancelling any pending grace timer.
    pub fn heartbeat(&self, session_id: &str) -> Result<Session, DomainError> {
        self.bump_generation_and_cancel_timer(session_id)?;

        let mut session = self.get(session_id)?;
        let was_readonly = session.status != SessionStatus::Live;
        session.mark_live();
        let saved = self.storage.upsert_session(session)?;

        if was_readonly {
            self.events.publish(
                &saved.project_id,
                Some(&saved.id),
                saved.active_task_id.as_deref(),
                DomainEvent::SessionStatusChanged {
                    project_id: saved.project_id.clone(),
                    session_id: saved.id.clone(),
                    status: SessionStatus::Live,
                },
            );
        }

        Ok(saved)
    }

    /// Notify that a session's transport disconnected.
    ///
    /// Starts the configured grace window (default 5s). If no reconnect (`attach` or `heartbeat`)
    /// arrives before the grace window expires, the session transitions to `readonly`.
    pub fn detach(&self, session_id: &str) -> Result<Session, DomainError> {
        let session = self.get(session_id)?;
        if self.grace_period.is_zero() {
            return self.transition_readonly(session_id);
        }

        let generation = {
            let mut map = self.lock_connections()?;
            let entry = map.entry(session_id.to_string()).or_default();
            if let Some(handle) = entry.pending_readonly.take() {
                handle.abort();
            }
            entry.generation = entry.generation.wrapping_add(1);
            entry.generation
        };

        let storage = self.storage.clone();
        let events = self.events.clone();
        let connections = self.connections.clone();
        let grace = self.grace_period;
        let sid = session_id.to_string();

        let join = tokio::spawn(async move {
            tokio::time::sleep(grace).await;

            let still_current = match connections.lock() {
                Ok(mut map) => match map.get_mut(&sid) {
                    Some(entry) if entry.generation == generation => {
                        entry.pending_readonly = None;
                        true
                    }
                    _ => false,
                },
                Err(_) => false,
            };

            if still_current {
                if let Err(err) = apply_readonly(&*storage, &*events, &sid) {
                    eprintln!("piqado: failed to transition session '{sid}' to readonly: {err}");
                }
            }
        });

        {
            let mut map = self.lock_connections()?;
            if let Some(entry) = map.get_mut(session_id) {
                if entry.generation == generation {
                    entry.pending_readonly = Some(join.abort_handle());
                } else {
                    join.abort();
                }
            }
        }

        Ok(session)
    }

    /// Immediately transition a session to `readonly` (cancelling any pending grace timer).
    pub fn transition_readonly(&self, session_id: &str) -> Result<Session, DomainError> {
        self.bump_generation_and_cancel_timer(session_id)?;
        apply_readonly(&*self.storage, &*self.events, session_id)
    }

    /// Update the session's active task pointer. Rejected if the session is `readonly`.
    pub fn set_active_task(
        &self,
        session_id: &str,
        task_id: Option<String>,
    ) -> Result<Session, DomainError> {
        let mut session = self.require_writable(session_id)?;

        if let Some(ref tid) = task_id {
            let task = self
                .storage
                .get_task(tid)?
                .ok_or_else(|| DomainError::NotFound {
                    entity: "task",
                    id: tid.clone(),
                })?;
            if task.project_id != session.project_id {
                return Err(DomainError::Conflict(format!(
                    "task '{}' belongs to project '{}', not session project '{}'",
                    task.id, task.project_id, session.project_id
                )));
            }
        }

        session.active_task_id = task_id.clone();
        session.touch();
        let saved = self.storage.upsert_session(session)?;

        self.events.publish(
            &saved.project_id,
            Some(&saved.id),
            saved.active_task_id.as_deref(),
            DomainEvent::SessionActiveTaskChanged {
                project_id: saved.project_id.clone(),
                session_id: saved.id.clone(),
                task_id,
            },
        );

        Ok(saved)
    }

    pub fn require_writable(&self, session_id: &str) -> Result<Session, DomainError> {
        let session = self.get(session_id)?;
        session.require_writable()?;
        Ok(session)
    }

    pub fn get(&self, session_id: &str) -> Result<Session, DomainError> {
        self.storage
            .get_session(session_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "session",
                id: session_id.to_string(),
            })
    }

    pub fn list_by_project(&self, project_id: &str) -> Result<Vec<Session>, DomainError> {
        self.storage.list_sessions_by_project(project_id)
    }

    fn lock_connections(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, ConnectionEntry>>, DomainError> {
        self.connections
            .lock()
            .map_err(|_| DomainError::Storage("session connections lock poisoned".to_string()))
    }

    fn bump_generation_and_cancel_timer(&self, session_id: &str) -> Result<(), DomainError> {
        let mut map = self.lock_connections()?;
        let entry = map.entry(session_id.to_string()).or_default();
        if let Some(handle) = entry.pending_readonly.take() {
            handle.abort();
        }
        entry.generation = entry.generation.wrapping_add(1);
        Ok(())
    }
}

fn apply_readonly(
    storage: &dyn Storage,
    events: &dyn EventBus,
    session_id: &str,
) -> Result<Session, DomainError> {
    let mut session = storage
        .get_session(session_id)?
        .ok_or_else(|| DomainError::NotFound {
            entity: "session",
            id: session_id.to_string(),
        })?;

    if session.status != SessionStatus::ReadOnly {
        session.mark_readonly();
        session = storage.upsert_session(session)?;
        events.publish(
            &session.project_id,
            Some(&session.id),
            session.active_task_id.as_deref(),
            DomainEvent::SessionStatusChanged {
                project_id: session.project_id.clone(),
                session_id: session.id.clone(),
                status: SessionStatus::ReadOnly,
            },
        );
    }

    events.publish(
        &session.project_id,
        Some(&session.id),
        session.active_task_id.as_deref(),
        DomainEvent::SessionDetached {
            project_id: session.project_id.clone(),
            session_id: session.id.clone(),
        },
    );

    Ok(session)
}
