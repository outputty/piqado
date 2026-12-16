use std::collections::VecDeque;
use std::sync::Mutex;

use tokio::sync::broadcast;

use crate::domain::{DomainEvent, EventEnvelope, EventScope, ReplayResult};
use crate::ports::EventBus;

const DEFAULT_CHANNEL_CAPACITY: usize = 256;
const DEFAULT_RETENTION_CAPACITY: usize = 1024;

struct EventLog {
    next_seq: u64,
    oldest_evicted_seq: u64,
    max_retained: usize,
    retained: VecDeque<EventEnvelope>,
}

impl EventLog {
    fn new(max_retained: usize) -> Self {
        let cap = max_retained.max(1);
        Self {
            next_seq: 0,
            oldest_evicted_seq: 0,
            max_retained: cap,
            retained: VecDeque::with_capacity(cap.min(1024)),
        }
    }

    fn record(
        &mut self,
        project_id: &str,
        session_id: Option<&str>,
        task_id: Option<&str>,
        event: DomainEvent,
    ) -> EventEnvelope {
        self.next_seq += 1;
        let envelope = EventEnvelope::new(
            self.next_seq,
            project_id,
            session_id.map(ToOwned::to_owned),
            task_id.map(ToOwned::to_owned),
            event,
        );
        if self.retained.len() >= self.max_retained {
            if let Some(evicted) = self.retained.pop_front() {
                self.oldest_evicted_seq = evicted.seq;
            }
        }
        self.retained.push_back(envelope.clone());
        envelope
    }

    fn replay_since(&self, after_seq: u64, scope: &EventScope) -> ReplayResult {
        if after_seq < self.oldest_evicted_seq || after_seq > self.next_seq {
            let oldest_available_seq = self
                .retained
                .front()
                .map(|e| e.seq)
                .unwrap_or(self.next_seq + 1);
            return ReplayResult::ResyncRequired {
                oldest_available_seq,
                latest_seq: self.next_seq,
            };
        }

        let events = self
            .retained
            .iter()
            .filter(|e| e.seq > after_seq && scope.matches(e))
            .cloned()
            .collect();
        ReplayResult::Events(events)
    }
}

/// In-process broadcast `EventBus` adapter with monotonic sequencing and bounded retention
/// for lossless SSE `Last-Event-ID` replay.
pub struct BroadcastEventBus {
    log: Mutex<EventLog>,
    tx: broadcast::Sender<EventEnvelope>,
}

impl BroadcastEventBus {
    pub fn new(channel_capacity: usize) -> Self {
        Self::with_retention(channel_capacity, DEFAULT_RETENTION_CAPACITY)
    }

    pub fn with_retention(channel_capacity: usize, max_retained: usize) -> Self {
        let (tx, _) = broadcast::channel(channel_capacity.max(16));
        Self {
            log: Mutex::new(EventLog::new(max_retained)),
            tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EventEnvelope> {
        self.tx.subscribe()
    }
}

impl Default for BroadcastEventBus {
    fn default() -> Self {
        Self::new(DEFAULT_CHANNEL_CAPACITY)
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
        let envelope = match self.log.lock() {
            Ok(mut log) => log.record(project_id, session_id, task_id, event),
            Err(poisoned) => poisoned
                .into_inner()
                .record(project_id, session_id, task_id, event),
        };
        // Sending returns Err only when there are zero active subscribers; event is still retained.
        let _ = self.tx.send(envelope.clone());
        envelope
    }

    fn latest_seq(&self) -> u64 {
        match self.log.lock() {
            Ok(log) => log.next_seq,
            Err(poisoned) => poisoned.into_inner().next_seq,
        }
    }

    fn replay_since(&self, after_seq: u64, scope: &EventScope) -> ReplayResult {
        match self.log.lock() {
            Ok(log) => log.replay_since(after_seq, scope),
            Err(poisoned) => poisoned.into_inner().replay_since(after_seq, scope),
        }
    }
}
