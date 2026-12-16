use std::sync::Arc;

use chrono::Utc;

use crate::domain::{DomainError, DomainEvent, Project, UpsertProjectInput};
use crate::ports::{EventBus, Storage};

#[derive(Clone)]
pub struct ProjectService {
    storage: Arc<dyn Storage>,
    events: Arc<dyn EventBus>,
}

impl ProjectService {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self { storage, events }
    }

    pub fn upsert(&self, input: UpsertProjectInput) -> Result<Project, DomainError> {
        let mut project = Project::new(input)?;
        if let Some(existing) = self.storage.get_project(&project.id)? {
            project.created_at = existing.created_at;
            project.updated_at = Utc::now().to_rfc3339();
        }
        let saved = self.storage.upsert_project(project)?;
        self.events.publish(
            &saved.id,
            None,
            None,
            DomainEvent::ProjectUpserted {
                project_id: saved.id.clone(),
                name: saved.name.clone(),
            },
        );
        Ok(saved)
    }

    pub fn get(&self, project_id: &str) -> Result<Project, DomainError> {
        self.storage
            .get_project(project_id)?
            .ok_or_else(|| DomainError::NotFound {
                entity: "project",
                id: project_id.to_string(),
            })
    }

    pub fn list(&self) -> Result<Vec<Project>, DomainError> {
        self.storage.list_projects()
    }
}
