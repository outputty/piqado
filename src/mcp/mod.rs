pub mod stdio;
pub mod tools;

use std::path::{Path, PathBuf};

use futures::StreamExt as _;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{
    Implementation, ListResourcesResult, PaginatedRequestParams, ProtocolVersion,
    ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ServerCapabilities, ServerConfig, SubscriptionFilter,
};
use rmcp::service::RequestContext;
use rmcp::{tool_handler, ErrorData as McpError, RoleServer, ServerHandler};

use crate::board::Question;
use crate::daemon::{DaemonClient, DaemonState};
use crate::store::BoardRecord;

pub const QUESTIONS_SKILL: &str = include_str!("../../skills/questions/SKILL.md");
pub const QUESTIONS_SKILL_URI: &str = "piqado://skills/questions";

#[derive(Clone)]
pub enum BoardBackend {
    InProcess(DaemonState),
    Remote(DaemonClient),
}

impl BoardBackend {
    pub async fn rpc(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, McpError> {
        match self {
            BoardBackend::InProcess(state) => state
                .rpc(method, params)
                .await
                .map_err(|e| McpError::invalid_params(e.to_string(), None)),
            BoardBackend::Remote(client) => client
                .rpc(method, params)
                .await
                .map_err(|e| McpError::invalid_params(e.to_string(), None)),
        }
    }

    pub async fn get_record(&self, workspace_dir: &Path) -> Result<BoardRecord, McpError> {
        let val = self
            .rpc(
                "board.get",
                serde_json::json!({ "workspace_dir": workspace_dir }),
            )
            .await?;
        serde_json::from_value(val).map_err(|e| McpError::internal_error(e.to_string(), None))
    }

    /// Waits until the user consciously sends the updated plan (`plan_sent` event) and `code`'s
    /// question tree has no open questions, then returns its ready answers.
    pub async fn wait_for_tree_ready(
        &self,
        workspace_dir: &Path,
        code: &str,
    ) -> Result<Vec<Question>, McpError> {
        match self {
            BoardBackend::InProcess(state) => {
                let mut rx = state.subscribe();
                loop {
                    match rx.recv().await {
                        Ok(ev) if ev.kind == "plan_sent" => {
                            let record = self.get_record(workspace_dir).await?;
                            let board = record.to_board();
                            let ready: Vec<Question> = board
                                .ready_to_send(code)
                                .map_err(|e| McpError::internal_error(e.to_string(), None))?
                                .into_iter()
                                .cloned()
                                .collect();
                            if !ready.is_empty() {
                                return Ok(ready);
                            }
                        }
                        Ok(_) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            return Err(McpError::internal_error(
                                "daemon event channel closed",
                                None,
                            ));
                        }
                    }
                }
            }
            BoardBackend::Remote(client) => {
                let resp = client
                    .http_client()
                    .get(format!("{}/events", client.base_url()))
                    .bearer_auth(&client.token)
                    .send()
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                let mut stream = resp.bytes_stream();
                loop {
                    match stream.next().await {
                        Some(Ok(bytes)) => {
                            if String::from_utf8_lossy(&bytes).contains("plan_sent") {
                                let record = self.get_record(workspace_dir).await?;
                                let board = record.to_board();
                                let ready: Vec<Question> = board
                                    .ready_to_send(code)
                                    .map_err(|e| McpError::internal_error(e.to_string(), None))?
                                    .into_iter()
                                    .cloned()
                                    .collect();
                                if !ready.is_empty() {
                                    return Ok(ready);
                                }
                            }
                        }
                        Some(Err(e)) => {
                            return Err(McpError::internal_error(e.to_string(), None));
                        }
                        None => {
                            return Err(McpError::internal_error("daemon SSE stream closed", None));
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct PiqadoMcpServer {
    pub(crate) backend: BoardBackend,
    pub(crate) default_workspace: Option<PathBuf>,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

impl PiqadoMcpServer {
    pub fn in_process(state: DaemonState) -> Self {
        Self {
            backend: BoardBackend::InProcess(state),
            default_workspace: None,
            tool_router: Self::tool_router(),
        }
    }

    pub fn remote(client: DaemonClient, default_workspace: Option<PathBuf>) -> Self {
        Self {
            backend: BoardBackend::Remote(client),
            default_workspace,
            tool_router: Self::tool_router(),
        }
    }

    pub(crate) async fn resolve_workspace(
        &self,
        explicit: Option<&str>,
        context: &RequestContext<RoleServer>,
    ) -> PathBuf {
        let ws = self.resolve_workspace_path(explicit, context).await;
        if let BoardBackend::InProcess(ref state) = self.backend {
            if crate::agents::sampling::peer_supports_sampling(&context.peer) {
                state
                    .register_sampling_peer(&ws, context.peer.clone())
                    .await;
            }
        }
        ws
    }

    async fn resolve_workspace_path(
        &self,
        explicit: Option<&str>,
        context: &RequestContext<RoleServer>,
    ) -> PathBuf {
        if let Some(ws) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(ws);
        }
        if let Some(ref ws) = self.default_workspace {
            return ws.clone();
        }
        if let Some(parts) = context.extensions.get::<axum::http::request::Parts>() {
            if let Some(val) = parts.headers.get("x-piqado-workspace") {
                if let Ok(s) = val.to_str() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return PathBuf::from(trimmed);
                    }
                }
            }
        }
        #[allow(deprecated)]
        if let Ok(roots) = context.peer.list_roots().await {
            for root in roots.roots {
                if let Some(path) = root.uri.strip_prefix("file://") {
                    if !path.is_empty() {
                        return PathBuf::from(path);
                    }
                }
            }
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }
}

#[tool_handler]
impl ServerHandler for PiqadoMcpServer {
    fn get_info(&self) -> ServerConfig {
        let caps = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .enable_resources_subscribe()
            .build();

        ServerConfig::new(caps)
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
            .with_server_info(Implementation::new("piqado", env!("CARGO_PKG_VERSION")))
            .with_instructions(QUESTIONS_SKILL)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let mut res = Resource::new(QUESTIONS_SKILL_URI, "questions");
        res.description =
            Some("How to ask the user with piqado's ask tool and handle answers".to_string());
        res.mime_type = Some("text/markdown".to_string());
        Ok(ListResourcesResult::with_all_items(vec![res]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        if request.uri == QUESTIONS_SKILL_URI {
            Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
                vec![ResourceContents::text(QUESTIONS_SKILL, QUESTIONS_SKILL_URI)],
            )))
        } else {
            Err(McpError::resource_not_found(
                format!("unknown resource: {}", request.uri),
                None,
            ))
        }
    }

    fn accepted_subscription_filter(
        &self,
        requested: &SubscriptionFilter,
    ) -> Option<SubscriptionFilter> {
        Some(requested.clone())
    }
}
