use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::domain::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_root: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertProjectInput {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_root: Option<String>,
}

impl Project {
    pub fn new(input: UpsertProjectInput) -> Result<Self, DomainError> {
        let id = input.id.trim();
        let name = input.name.trim();
        if id.is_empty() {
            return Err(DomainError::Validation(
                "project id must not be empty".to_string(),
            ));
        }
        if name.is_empty() {
            return Err(DomainError::Validation(
                "project name must not be empty".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        Ok(Self {
            id: id.to_string(),
            name: name.to_string(),
            repo_root: input
                .repo_root
                .map(|r| r.trim().to_string())
                .filter(|r| !r.is_empty()),
            created_at: now.clone(),
            updated_at: now,
        })
    }
}
