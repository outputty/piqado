use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::broadcast;

use crate::domain::{DomainEvent, EventEnvelope};
use crate::ports::EventBus;

/// In-process broadcast `EventBus` adapter assigning monotonic sequence numbers.
pub struct BroadcastEventBus {
    seq: AtomicU64,
    tx: broadcast::Sender<EventEnvelope>,
}

impl BroadcastEventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(16));
        Self {
            seq: AtomicU64::new(0),
            tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EventEnvelope> {
        self.tx.subscribe()
    }

    pub fn latest_seq(&self) -> u64 {
        self.seq.load(Ordering::SeqCst)
    }
}

impl Default for BroadcastEventBus {
    fn default() -> Self {
        Self::new(256)
    }
}

impl EventBus for BroadcastEventBus {
    fn publish(
        &self,
        project_id: &str,
        session_id: Option<&str>,
        task_id: Option<&str>,
        event: DomainEvent,
    ) -> EventEnvelope {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let envelope = EventEnvelope::new(
            seq,
            project_id,
            session_id.map(ToOwned::to_owned),
            task_id.map(ToOwned::to_owned),
            event,
        );
        let _ = self.tx.send(envelope.clone());
        envelope
    }
}
