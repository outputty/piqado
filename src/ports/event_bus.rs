use crate::domain::{DomainEvent, EventEnvelope, EventScope, ReplayResult};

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

    /// Most recently assigned monotonic sequence number (`0` before any event).
    fn latest_seq(&self) -> u64;

    /// Replay retained events strictly after `after_seq` matching `scope`, or signal
    /// `ReplayResult::ResyncRequired` if `after_seq` is older than the retention window.
    fn replay_since(&self, after_seq: u64, scope: &EventScope) -> ReplayResult;
}
