pub mod pi_rpc;
pub mod sampling;
pub mod summary;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("no MCP sampling client or pi CLI available; Q&A and Summary steering remain active")]
    Unavailable,

    #[error("context request timed out after {timeout_ms}ms")]
    ContextTimeout { timeout_ms: u64 },

    #[error("MCP sampling error: {0}")]
    Sampling(String),

    #[error("pi RPC error: {0}")]
    PiRpc(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Store(#[from] crate::store::StoreError),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionContext {
    #[serde(
        default,
        alias = "firstUserMessage",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_user_message: Option<String>,
    #[serde(default, alias = "recentReplies")]
    pub recent_replies: Vec<String>,
    #[serde(default, alias = "availableModels")]
    pub available_models: Vec<String>,
    #[serde(
        default,
        alias = "activeModel",
        alias = "sessionModel",
        skip_serializing_if = "Option::is_none"
    )]
    pub session_model: Option<String>,
}

/// Picks the newest model of `family` (e.g. `"neon"` or `"hydrogen"`): preferring the session's
/// own provider, else any matching model, else `session`.
pub fn newest_of_family(
    family: &str,
    available: &[String],
    session: Option<&str>,
) -> Option<String> {
    let needle = family.to_ascii_lowercase();
    let mut members: Vec<String> = available
        .iter()
        .filter(|m| m.to_ascii_lowercase().contains(&needle))
        .cloned()
        .collect();
    members.sort();

    if let Some(sess) = session {
        if let Some(provider) = sess.split('/').next() {
            let prefix = format!("{provider}/");
            if let Some(own) = members.iter().rfind(|m| m.starts_with(&prefix)) {
                return Some(own.clone());
            }
        }
    }

    members.pop().or_else(|| session.map(ToOwned::to_owned))
}

/// Picks the Neon model for question/section agents.
pub fn agent_model(available: &[String], session: Option<&str>) -> Option<String> {
    newest_of_family("neon", available, session)
}

/// Picks the Hydrogen model for round summaries.
pub fn summary_model(available: &[String], session: Option<&str>) -> Option<String> {
    newest_of_family("hydrogen", available, session)
}

/// Picks a fast model for interactive Discussion replies (Hydrogen with `:low` thinking).
pub fn discussion_model(available: &[String], session: Option<&str>) -> Option<String> {
    let base = summary_model(available, session)?;
    if base.contains(':') {
        Some(base)
    } else {
        Some(format!("{base}:low"))
    }
}
