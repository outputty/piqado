use crate::domain::{DomainEvent, EventEnvelope};

/// Backend-agnostic domain event bus port.
///
/// Services publish typed `DomainEvent`s through this port without knowing whether
/// listeners are SSE clients, MCP resource subscribers, TUI actors, or tests.
pub trait EventBus: Send + Sync {
    fn publish(
        &self,
        project_id: &str,
        session_id: Option<&str>,
        task_id: Option<&str>,
        event: DomainEvent,
    ) -> EventEnvelope;
}
