use async_trait::async_trait;

use crate::domain::{ExternalLink, SyncError, SyncPullResult, TodoItem};

/// Pluggable external issue tracker sync boundary (GitHub Issues, Linear, Jira, etc.).
///
/// Core todo/task storage remains completely provider-agnostic; adapters implement this
/// trait and register with `SyncService`.
#[async_trait]
pub trait SyncProvider: Send + Sync {
    fn name(&self) -> &'static str;

    async fn pull(
        &self,
        project_id: &str,
        cursor: Option<&str>,
    ) -> Result<SyncPullResult, SyncError>;

    async fn push(&self, item: &TodoItem) -> Result<ExternalLink, SyncError>;
}
