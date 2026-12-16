use rmcp::model::{
    ListResourceTemplatesResult, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ResourceTemplate,
};
use rmcp::ErrorData as McpError;

use crate::mcp::skills;
use crate::mcp::{BoardBackend, QUESTIONS_SKILL, QUESTIONS_SKILL_URI};
use crate::services::SkillService;

pub const PROJECT_TEMPLATE_URI: &str = "piqado://projects/{id}";
pub const SESSION_TEMPLATE_URI: &str = "piqado://sessions/{id}";
pub const TASK_QUESTIONS_TEMPLATE_URI: &str = "piqado://tasks/{id}/questions";
pub const TASK_TODOS_TEMPLATE_URI: &str = "piqado://tasks/{id}/todos";

pub fn list_resource_templates() -> ListResourceTemplatesResult {
    let templates = vec![
        ResourceTemplate::new(PROJECT_TEMPLATE_URI, "Project")
            .with_description("Project metadata and active sessions/tasks")
            .with_mime_type("application/json"),
        ResourceTemplate::new(SESSION_TEMPLATE_URI, "Session")
            .with_description("Session state, liveness (live/readonly), and active task pointer")
            .with_mime_type("application/json"),
        ResourceTemplate::new(TASK_QUESTIONS_TEMPLATE_URI, "Task Questions")
            .with_description("Task-owned Q&A board, options, and answers")
            .with_mime_type("application/json"),
        ResourceTemplate::new(TASK_TODOS_TEMPLATE_URI, "Task Todos")
            .with_description("Task-owned hierarchical todos and sync state")
            .with_mime_type("application/json"),
    ];
    ListResourceTemplatesResult::with_all_items(templates)
}

pub fn list_resources(skill_service: &SkillService) -> Vec<Resource> {
    let mut resources = vec![
        Resource::new(QUESTIONS_SKILL_URI, "questions")
            .with_description(
                "How to ask the user with piqado's ask tool, handle answers, and write ticket summaries.",
            )
            .with_mime_type("text/markdown"),
    ];
    resources.extend(skills::skill_resources(skill_service));
    resources
}

pub async fn read_resource(
    backend: &BoardBackend,
    skill_service: &SkillService,
    uri: &str,
) -> Result<ReadResourceResponse, McpError> {
    if uri == QUESTIONS_SKILL_URI {
        return Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
            vec![ResourceContents::text(QUESTIONS_SKILL, uri).with_mime_type("text/markdown")],
        )));
    }

    if let Some(resp) = skills::read_skill_file(skill_service, uri) {
        return Ok(resp);
    }

    if let Some(project_id) = uri.strip_prefix("piqado://projects/") {
        let project = backend
            .v2_rpc(
                "project.get",
                serde_json::json!({ "project_id": project_id }),
            )
            .await?;
        let text = serde_json::to_string_pretty(&project)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        return Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
            vec![ResourceContents::text(text, uri).with_mime_type("application/json")],
        )));
    }

    if let Some(session_id) = uri.strip_prefix("piqado://sessions/") {
        let snap = backend
            .v2_rpc(
                "session.snapshot",
                serde_json::json!({ "session_id": session_id }),
            )
            .await?;
        let text = serde_json::to_string_pretty(&snap)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        return Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
            vec![ResourceContents::text(text, uri).with_mime_type("application/json")],
        )));
    }

    if let Some(rest) = uri.strip_prefix("piqado://tasks/") {
        if let Some(task_id) = rest.strip_suffix("/questions") {
            let questions = backend
                .v2_rpc("question.list", serde_json::json!({ "task_id": task_id }))
                .await?;
            let text = serde_json::to_string_pretty(&questions)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            return Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
                vec![ResourceContents::text(text, uri).with_mime_type("application/json")],
            )));
        }
        if let Some(task_id) = rest.strip_suffix("/todos") {
            let task = backend
                .v2_rpc("task.get", serde_json::json!({ "task_id": task_id }))
                .await?;
            let todos = backend
                .v2_rpc("todo.list", serde_json::json!({ "task_id": task_id }))
                .await?;
            let text = serde_json::to_string_pretty(&serde_json::json!({
                "task_id": task_id,
                "task": task,
                "todos": todos,
            }))
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            return Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
                vec![ResourceContents::text(text, uri).with_mime_type("application/json")],
            )));
        }
    }

    Err(McpError::resource_not_found(
        format!("unknown resource: {uri}"),
        None,
    ))
}

/// Map a v2 `EventEnvelope` to the canonical `piqado://...` resource URI(s) affected.
pub fn resource_uris_for_event(envelope: &crate::domain::EventEnvelope) -> Vec<String> {
    let mut uris = Vec::new();
    match &envelope.event {
        crate::domain::DomainEvent::ProjectUpserted { project_id, .. } => {
            uris.push(format!("piqado://projects/{project_id}"));
        }
        crate::domain::DomainEvent::SessionAttached { session_id, .. }
        | crate::domain::DomainEvent::SessionDetached { session_id, .. }
        | crate::domain::DomainEvent::SessionStatusChanged { session_id, .. }
        | crate::domain::DomainEvent::SessionActiveTaskChanged { session_id, .. } => {
            uris.push(format!("piqado://sessions/{session_id}"));
        }
        crate::domain::DomainEvent::TaskCreated {
            project_id,
            task_id,
            ..
        }
        | crate::domain::DomainEvent::TaskUpdated {
            project_id,
            task_id,
            ..
        } => {
            uris.push(format!("piqado://projects/{project_id}"));
            uris.push(format!("piqado://tasks/{task_id}/questions"));
        }
        crate::domain::DomainEvent::QuestionAsked { task_id, .. }
        | crate::domain::DomainEvent::QuestionAnswered { task_id, .. }
        | crate::domain::DomainEvent::QuestionDropped { task_id, .. }
        | crate::domain::DomainEvent::DiscussionMessageAdded { task_id, .. }
        | crate::domain::DomainEvent::SummaryUpdated { task_id, .. }
        | crate::domain::DomainEvent::CheckpointRecorded { task_id, .. } => {
            uris.push(format!("piqado://tasks/{task_id}/questions"));
        }
        crate::domain::DomainEvent::TodoUpserted { task_id, .. }
        | crate::domain::DomainEvent::TodoDeleted { task_id, .. } => {
            uris.push(format!("piqado://tasks/{task_id}/todos"));
        }
    }
    uris
}
