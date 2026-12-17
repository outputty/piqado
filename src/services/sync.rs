use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::Utc;
use uuid::Uuid;

use crate::domain::{
    DomainError, DomainEvent, ExternalLink, SyncCursor, SyncError, SyncRunReport, SyncState,
    TodoItem,
};
use crate::ports::{EventBus, Storage, SyncProvider};

/// Orchestrates bidirectional synchronization between local `TodoItem`s and pluggable
/// `SyncProvider` adapters (GitHub Issues, Linear, Jira, or mock test providers).
#[derive(Clone)]
pub struct SyncService {
    storage: Arc<dyn Storage>,
    events: Arc<dyn EventBus>,
    providers: Arc<RwLock<HashMap<String, Arc<dyn SyncProvider>>>>,
}

impl SyncService {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self {
            storage,
            events,
            providers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn register_provider(&self, provider: Arc<dyn SyncProvider>) -> Result<(), DomainError> {
        let mut guard = self
            .providers
            .write()
            .map_err(|_| DomainError::Storage("sync providers lock poisoned".to_string()))?;
        guard.insert(provider.name().to_string(), provider);
        Ok(())
    }

    pub fn list_providers(&self) -> Result<Vec<String>, DomainError> {
        let guard = self
            .providers
            .read()
            .map_err(|_| DomainError::Storage("sync providers lock poisoned".to_string()))?;
        let mut names: Vec<String> = guard.keys().cloned().collect();
        names.sort();
        Ok(names)
    }

    fn get_provider(&self, name: &str) -> Result<Arc<dyn SyncProvider>, SyncError> {
        let guard = self
            .providers
            .read()
            .map_err(|_| DomainError::Storage("sync providers lock poisoned".to_string()))?;
        guard
            .get(name)
            .cloned()
            .ok_or_else(|| SyncError::ProviderNotFound(name.to_string()))
    }

    /// Run a full pull + push sync cycle for `(project_id, provider_name)`.
    ///
    /// `on_progress(completed, total, message)` is invoked at each stage so callers (such
    /// as MCP 2.0 Tasks) can stream `notifications/progress` to clients.
    pub async fn run_sync<F>(
        &self,
        project_id: &str,
        provider_name: &str,
        default_task_id: Option<&str>,
        mut on_progress: F,
    ) -> Result<SyncRunReport, SyncError>
    where
        F: FnMut(u64, Option<u64>, String) + Send,
    {
        if self.storage.get_project(project_id)?.is_none() {
            return Err(DomainError::NotFound {
                entity: "project",
                id: project_id.to_string(),
            }
            .into());
        }
        let provider = self.get_provider(provider_name)?;

        let existing_cursor = self.storage.get_sync_cursor(project_id, provider_name)?;
        let cursor_str = existing_cursor.as_ref().and_then(|c| c.cursor.as_deref());

        on_progress(0, None, format!("Pulling items from {provider_name}"));
        let pull_result = provider.pull(project_id, cursor_str).await?;

        let fallback_task_id = match default_task_id {
            Some(tid) => Some(tid.to_string()),
            None => self
                .storage
                .list_tasks_by_project(project_id)?
                .into_iter()
                .next()
                .map(|t| t.id),
        };

        let existing_todos = self.storage.list_todos_by_project(project_id)?;
        let mut by_external_id: HashMap<String, TodoItem> = existing_todos
            .iter()
            .filter_map(|t| {
                let ext = t.external.as_ref()?;
                if ext.provider == provider_name {
                    Some((ext.external_id.clone(), t.clone()))
                } else {
                    None
                }
            })
            .collect();

        let mut pulled = 0usize;
        let mut conflicts = 0usize;
        let now = Utc::now().to_rfc3339();
        let pull_total = pull_result.items.len() as u64;

        let mut pending_parents: Vec<(String, String)> = Vec::new();

        for (idx, remote) in pull_result.items.into_iter().enumerate() {
            on_progress(
                idx as u64 + 1,
                Some(pull_total.max(1)),
                format!("Applying pulled item {}", remote.external_id),
            );

            if let Some(mut local) = by_external_id.get(&remote.external_id).cloned() {
                let local_ext = local.external.clone();
                let is_conflict = local_ext.as_ref().is_some_and(|ext| {
                    ext.sync_state == SyncState::Conflict
                        || (ext.sync_state == SyncState::PendingPush && ext.etag != remote.etag)
                });

                if is_conflict {
                    if let Some(ref mut ext) = local.external {
                        ext.sync_state = SyncState::Conflict;
                    }
                    local.updated_at = now.clone();
                    let saved = self.storage.upsert_todo(local)?;
                    self.emit_upserted(&saved);
                    by_external_id.insert(remote.external_id.clone(), saved);
                    conflicts += 1;
                } else {
                    local.kind = remote.kind;
                    local.subject = remote.subject;
                    local.status = remote.status;
                    local.plan = remote.plan;
                    local.summary = remote.summary;
                    local.pr_url = remote.pr_url;
                    local.external = Some(ExternalLink {
                        provider: provider_name.to_string(),
                        external_id: remote.external_id.clone(),
                        external_url: remote.external_url,
                        etag: remote.etag,
                        sync_state: SyncState::Synced,
                        last_synced_at: Some(now.clone()),
                    });
                    local.updated_at = now.clone();
                    let saved = self.storage.upsert_todo(local)?;
                    self.emit_upserted(&saved);
                    if let Some(parent_ext) = remote.parent_external_id {
                        pending_parents.push((saved.id.clone(), parent_ext));
                    }
                    by_external_id.insert(remote.external_id.clone(), saved);
                    pulled += 1;
                }
            } else {
                let task_id = remote
                    .task_id
                    .or_else(|| fallback_task_id.clone())
                    .ok_or_else(|| {
                        DomainError::Validation(format!(
                            "no task available in project '{project_id}' for pulled item '{}'",
                            remote.external_id
                        ))
                    })?;
                let id = format!("todo-{}", Uuid::new_v4().simple());
                let mut item = TodoItem::new(id, project_id, task_id, remote.kind, remote.subject)?;
                item.status = remote.status;
                item.plan = remote.plan;
                item.summary = remote.summary;
                item.pr_url = remote.pr_url;
                item.external = Some(ExternalLink {
                    provider: provider_name.to_string(),
                    external_id: remote.external_id.clone(),
                    external_url: remote.external_url,
                    etag: remote.etag,
                    sync_state: SyncState::Synced,
                    last_synced_at: Some(now.clone()),
                });
                let saved = self.storage.upsert_todo(item)?;
                self.emit_upserted(&saved);
                if let Some(parent_ext) = remote.parent_external_id {
                    pending_parents.push((saved.id.clone(), parent_ext));
                }
                by_external_id.insert(remote.external_id.clone(), saved);
                pulled += 1;
            }
        }

        // Resolve parent_external_id links after all pulled items exist.
        for (child_id, parent_ext_id) in pending_parents {
            if let Some(parent_item) = by_external_id.get(&parent_ext_id) {
                if let Some(mut child) = self.storage.get_todo(&child_id)? {
                    if child.task_id == parent_item.task_id
                        && child.id != parent_item.id
                        && child.parent_id.as_deref() != Some(parent_item.id.as_str())
                    {
                        child.parent_id = Some(parent_item.id.clone());
                        child.updated_at = now.clone();
                        let saved = self.storage.upsert_todo(child)?;
                        self.emit_upserted(&saved);
                    }
                }
            }
        }

        // Push local_only and pending_push items for this provider.
        let to_push: Vec<TodoItem> = self
            .storage
            .list_todos_by_project(project_id)?
            .into_iter()
            .filter(|t| match &t.external {
                None => true,
                Some(ext) => {
                    ext.provider == provider_name && ext.sync_state == SyncState::PendingPush
                }
            })
            .collect();

        let push_total = to_push.len() as u64;
        let combined_total = (pull_total + push_total).max(1);
        let mut pushed = 0usize;

        for (idx, mut item) in to_push.into_iter().enumerate() {
            on_progress(
                pull_total + idx as u64 + 1,
                Some(combined_total),
                format!("Pushing todo '{}'", item.subject),
            );
            match provider.push(&item).await {
                Ok(mut link) => {
                    link.sync_state = SyncState::Synced;
                    link.last_synced_at = Some(Utc::now().to_rfc3339());
                    item.external = Some(link);
                    item.updated_at = Utc::now().to_rfc3339();
                    let saved = self.storage.upsert_todo(item)?;
                    self.emit_upserted(&saved);
                    pushed += 1;
                }
                Err(SyncError::Conflict { .. }) => {
                    if let Some(ref mut ext) = item.external {
                        ext.sync_state = SyncState::Conflict;
                    } else {
                        item.external = Some(ExternalLink {
                            provider: provider_name.to_string(),
                            external_id: item.id.clone(),
                            external_url: None,
                            etag: None,
                            sync_state: SyncState::Conflict,
                            last_synced_at: None,
                        });
                    }
                    item.updated_at = Utc::now().to_rfc3339();
                    let saved = self.storage.upsert_todo(item)?;
                    self.emit_upserted(&saved);
                    conflicts += 1;
                }
                Err(other) => return Err(other),
            }
        }

        let next_cursor = pull_result
            .next_cursor
            .or_else(|| existing_cursor.and_then(|c| c.cursor));
        self.storage.upsert_sync_cursor(SyncCursor {
            project_id: project_id.to_string(),
            provider: provider_name.to_string(),
            cursor: next_cursor.clone(),
            updated_at: Utc::now().to_rfc3339(),
        })?;

        on_progress(
            pull_total + push_total,
            Some((pull_total + push_total).max(1)),
            format!(
                "Sync complete ({provider_name}): pulled={pulled}, pushed={pushed}, conflicts={conflicts}"
            ),
        );

        Ok(SyncRunReport {
            provider: provider_name.to_string(),
            project_id: project_id.to_string(),
            pulled,
            pushed,
            conflicts,
            cursor: next_cursor,
        })
    }

    fn emit_upserted(&self, todo: &TodoItem) {
        self.events.publish(
            &todo.project_id,
            None,
            Some(&todo.task_id),
            DomainEvent::TodoUpserted {
                project_id: todo.project_id.clone(),
                task_id: todo.task_id.clone(),
                todo_id: todo.id.clone(),
                title: todo.subject.clone(),
                status: todo.status.as_str().to_string(),
                steered_by_user: todo.steered_by_user,
                plan: todo.plan.clone(),
            },
        );
    }
}
