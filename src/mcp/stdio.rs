use std::path::PathBuf;

use rmcp::ServiceExt;

use crate::daemon::ensure_daemon;
use crate::mcp::PiqadoMcpServer;

/// Runs the MCP 2.0 stdio shim, auto-starting/connecting to the local daemon.
pub async fn run_stdio_mcp(
    workspace: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    port: Option<u16>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = ensure_daemon(data_dir, port, None).await?;
    let server = PiqadoMcpServer::remote(client, workspace);
    let running = server.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}
