#![forbid(unsafe_code)]
#![deny(clippy::wildcard_imports, clippy::await_holding_lock)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use piqado::daemon::{connect_running, format_status, run_daemon, DEFAULT_PORT};
use piqado::mcp::stdio::run_stdio_mcp;
use piqado::tui::run_tui;

#[derive(Parser)]
#[command(
    name = "piqado",
    version,
    about = "Local Q&A board daemon, MCP server, and TUI"
)]
struct Cli {
    #[arg(long, env = "PIQADO_PORT")]
    port: Option<u16>,
    #[arg(long, env = "PIQADO_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the local HTTP/SSE/RPC daemon on loopback (127.0.0.1)
    Daemon {
        #[arg(long, default_value_t = DEFAULT_PORT, env = "PIQADO_PORT")]
        port: u16,
        #[arg(long, env = "PIQADO_DATA_DIR")]
        data_dir: Option<PathBuf>,
    },
    /// Print daemon running state and workspace counts
    Status {
        #[arg(long, env = "PIQADO_PORT")]
        port: Option<u16>,
        #[arg(long, env = "PIQADO_DATA_DIR")]
        data_dir: Option<PathBuf>,
    },
    /// Run the MCP 2.0 stdio shim
    Mcp {
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long, env = "PIQADO_PORT")]
        port: Option<u16>,
        #[arg(long, env = "PIQADO_DATA_DIR")]
        data_dir: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Some(Commands::Daemon { port, data_dir }) => {
            if let Err(err) = run_daemon(data_dir, port).await {
                eprintln!("piqado daemon error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Some(Commands::Status { port, data_dir }) => match connect_running(data_dir, port).await {
            Ok(Some(client)) => match client.health().await {
                Ok(health) => {
                    println!("{}", format_status(&health));
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("piqado daemon error: {err}");
                    ExitCode::FAILURE
                }
            },
            Ok(None) => {
                println!("piqado daemon is not running");
                ExitCode::FAILURE
            }
            Err(err) => {
                eprintln!("piqado status error: {err}");
                ExitCode::FAILURE
            }
        },
        Some(Commands::Mcp {
            workspace,
            port,
            data_dir,
        }) => {
            if let Err(err) = run_stdio_mcp(workspace, data_dir, port).await {
                eprintln!("piqado mcp error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        None => {
            if let Err(err) = run_tui(cli.data_dir, cli.port).await {
                eprintln!("piqado tui error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
    }
}
