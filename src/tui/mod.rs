pub mod app;
pub mod markdown;
pub mod mermaid;
pub mod question;
pub mod section;
pub mod sidebar;
pub mod summary;

use std::io;
use std::path::PathBuf;

use crossterm::event::{DisableMouseCapture, EnableMouseCapture, Event, EventStream};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures::StreamExt as _;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::widgets::Paragraph;
use ratatui::{Frame, Terminal};
use tokio::sync::mpsc;

use crate::board::AnswerBy;
use crate::daemon::{ensure_daemon, DaemonClient};
use crate::store::BoardRecord;
use crate::tui::app::{ActivePage, App, TuiAction};
use crate::tui::question::render_question_page;
use crate::tui::section::render_section_page;
use crate::tui::sidebar::render_sidebar;
use crate::tui::summary::render_summary_page;

/// Renders the entire TUI frame onto `frame` (used both by the live terminal loop and `TestBackend`).
pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let collapsed = app.is_sidebar_collapsed(area.width);

    let main_area = if collapsed {
        app.layout.sidebar_area = Rect::default();
        app.layout.workspace_tabs.clear();
        app.layout.sidebar_items.clear();
        area
    } else {
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(30), Constraint::Min(20)])
            .split(area);
        render_sidebar(frame, chunks[0], app);
        chunks[1]
    };

    app.layout.main_area = main_area;

    let Some(record) = app.current_board().cloned() else {
        frame.render_widget(
            Paragraph::new("No active boards yet. Ask a question via MCP to start."),
            main_area,
        );
        return;
    };
    let board = record.to_board();

    match app.active_page.clone() {
        ActivePage::Summary => render_summary_page(frame, main_area, app, &board),
        ActivePage::Section(sec) => render_section_page(frame, main_area, app, &board, &sec),
        ActivePage::Question(code) => render_question_page(frame, main_area, app, &board, &code),
    }
}

/// Executes a `TuiAction` against the daemon over RPC.
pub async fn execute_action(
    client: &DaemonClient,
    action: TuiAction,
) -> Result<bool, crate::daemon::DaemonError> {
    match action {
        TuiAction::Quit => return Ok(true),
        TuiAction::Answer {
            workspace_dir,
            code,
            answer,
            notes,
        } => {
            client
                .rpc(
                    "board.finalize",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "answer": answer,
                        "notes": notes,
                        "by": AnswerBy::User,
                    }),
                )
                .await?;
        }
        TuiAction::Withdraw {
            workspace_dir,
            code,
        } => {
            client
                .rpc(
                    "board.withdraw",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                    }),
                )
                .await?;
        }
        TuiAction::Steer {
            workspace_dir,
            text,
        } => {
            client
                .rpc(
                    "board.steer",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "text": text,
                    }),
                )
                .await?;
        }
        TuiAction::AskAgent {
            workspace_dir,
            code,
            text,
        } => {
            client
                .rpc(
                    "board.add_message",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "from": "user",
                        "text": text,
                    }),
                )
                .await?;
        }
        TuiAction::AskSection {
            workspace_dir,
            section,
            text,
        } => {
            client
                .rpc(
                    "board.add_section_message",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "section": section,
                        "from": "user",
                        "text": text,
                    }),
                )
                .await?;
        }
        TuiAction::PickChoice {
            workspace_dir,
            code,
            index,
            picks,
        } => {
            client
                .rpc(
                    "board.pick_choice",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "index": index,
                        "picks": picks,
                    }),
                )
                .await?;
        }
        TuiAction::ArchiveBoard { workspace_dir } => {
            client
                .rpc(
                    "board.archive",
                    serde_json::json!({ "workspace_dir": workspace_dir }),
                )
                .await?;
        }
        TuiAction::ToggleHideAnswered {
            workspace_dir,
            hide,
        } => {
            client
                .rpc(
                    "board.toggle_hide_answered",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "hide_answered": hide,
                    }),
                )
                .await?;
        }
    }
    Ok(false)
}

pub async fn run_tui(
    data_dir: Option<PathBuf>,
    port: Option<u16>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = ensure_daemon(data_dir, port, None).await?;
    let initial_val = client.rpc("board.list", serde_json::json!({})).await?;
    let boards: Vec<BoardRecord> = serde_json::from_value(initial_val)?;
    let mut app = App::new(boards);

    let (sse_tx, mut sse_rx) = mpsc::channel::<()>(16);
    let sse_client = client.clone();
    tokio::spawn(async move {
        if let Ok(resp) = sse_client
            .http_client()
            .get(format!("{}/events", sse_client.base_url()))
            .bearer_auth(&sse_client.token)
            .send()
            .await
        {
            let mut stream = resp.bytes_stream();
            while let Some(Ok(_)) = stream.next().await {
                if sse_tx.send(()).await.is_err() {
                    break;
                }
            }
        }
    });

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut events = EventStream::new();
    let res: Result<(), Box<dyn std::error::Error + Send + Sync>> = loop {
        terminal.draw(|f| render(f, &mut app))?;

        tokio::select! {
            Some(Ok(evt)) = events.next() => {
                let action = match evt {
                    Event::Key(k) => app.handle_key(k),
                    Event::Mouse(m) => app.handle_mouse(m),
                    _ => None,
                };
                if let Some(act) = action {
                    match execute_action(&client, act).await {
                        Ok(true) => break Ok(()),
                        Ok(false) => {
                            if let Ok(val) = client.rpc("board.list", serde_json::json!({})).await {
                                if let Ok(boards) = serde_json::from_value::<Vec<BoardRecord>>(val) {
                                    app.apply_boards(boards);
                                }
                            }
                        }
                        Err(e) => {
                            app.status_message = Some(e.to_string());
                        }
                    }
                }
            }
            Some(()) = sse_rx.recv() => {
                if let Ok(val) = client.rpc("board.list", serde_json::json!({})).await {
                    if let Ok(boards) = serde_json::from_value::<Vec<BoardRecord>>(val) {
                        app.apply_boards(boards);
                    }
                }
            }
        }
    };

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    res
}
