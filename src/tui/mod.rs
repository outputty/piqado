pub mod app;
pub mod markdown;
pub mod mermaid;
pub mod question;
pub mod section;
pub mod sidebar;
pub mod summary;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use futures::StreamExt as _;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap,
};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::board::AnswerBy;
use crate::daemon::{ensure_daemon, DaemonClient};
use crate::store::BoardRecord;
use crate::tui::app::{ActivePage, App, Focus, TuiAction};
use crate::tui::question::render_question_page;
use crate::tui::section::render_section_page;
use crate::tui::sidebar::render_sidebar;
use crate::tui::summary::render_summary_page;

/// Asynchronous events delivered into the TUI loop without blocking redraws.
enum AppEvent {
    BoardsUpdated(Vec<BoardRecord>),
    ActionError(String),
}

/// Renders the entire TUI frame onto `frame` (used both by the live terminal loop and `TestBackend`).
pub fn render(frame: &mut Frame, app: &mut App) {
    let full = frame.area();
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(full);
    let header_area = root[0];
    let area = root[1];
    let toolbar_area = root[2];

    render_workspace_header(frame, header_area, app);

    if app.zoomed && app.focus == Focus::Sidebar {
        app.layout.main_area = Rect::default();
        app.layout.question_area = None;
        app.layout.answers_area = None;
        app.layout.discussion_area = None;
        app.layout.composer_area = None;
        render_sidebar(frame, area, app);
        render_toolbar(frame, toolbar_area, app);
        return;
    }

    let collapsed = app.zoomed || app.is_sidebar_collapsed(area.width);
    let main_area = if collapsed {
        app.layout.sidebar_area = Rect::default();
        app.layout.sidebar_items.clear();
        area
    } else {
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(32), Constraint::Min(20)])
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
        render_toolbar(frame, toolbar_area, app);
        return;
    };
    let board = record.to_board();

    match app.active_page.clone() {
        ActivePage::Summary => render_summary_page(frame, main_area, app, &board),
        ActivePage::Section(sec) => render_section_page(frame, main_area, app, &board, &sec),
        ActivePage::Question(code) => render_question_page(frame, main_area, app, &board, &code),
    }

    render_toolbar(frame, toolbar_area, app);
}

fn render_workspace_header(frame: &mut Frame, area: Rect, app: &mut App) {
    app.layout.workspace_tabs.clear();
    let mut spans = vec![Span::styled(
        " piqado ",
        Style::default()
            .fg(Color::Black)
            .bg(Color::White)
            .add_modifier(Modifier::BOLD),
    )];
    spans.push(Span::styled(" │ ", Style::default().fg(Color::DarkGray)));

    let mut x = area.x.saturating_add(11);
    for (idx, b) in app.boards.iter().enumerate() {
        let name = Path::new(&b.workspace_dir)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&b.workspace_key);
        let open_cnt = b
            .questions
            .iter()
            .filter(|q| q.status == crate::board::QuestionStatus::Open)
            .count();
        let label = if open_cnt > 0 {
            format!(" {name} ({open_cnt}) ")
        } else {
            format!(" {name} ")
        };
        let w = label.chars().count() as u16;
        if x + w <= area.x + area.width {
            app.layout
                .workspace_tabs
                .push((Rect::new(x, area.y, w, 1), idx));
        }
        x = x.saturating_add(w + 1);

        let style = if idx == app.active_workspace_idx {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(label, style));
        spans.push(Span::raw(" "));
    }
    if app.boards.is_empty() {
        spans.push(Span::styled(
            "No active workspaces",
            Style::default().fg(Color::DarkGray),
        ));
    } else {
        spans.push(Span::styled(
            " (w switch worktree)",
            Style::default().fg(Color::DarkGray),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_toolbar(frame: &mut Frame, area: Rect, app: &App) {
    let (badge, tips) = if app.is_composing() {
        (
            " COMPOSING ",
            " Enter send • Shift+Enter newline • Drop image to attach • Ctrl+x clear images • Esc back",
        )
    } else if app.zoomed {
        (
            " ZOOMED ",
            " z/Esc restore • Shift+↑↓ scroll • Tab panel • e details • i discuss • q quit",
        )
    } else {
        (
            " NORMAL ",
            " ↑↓ select • Shift+↑↓ scroll • e details • Space toggle • Enter submit • Tab panel • z zoom • w worktree • i discuss • q quit",
        )
    };
    let badge_style = if app.is_composing() {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    };
    let mut spans = vec![
        Span::styled(badge, badge_style),
        Span::styled(tips, Style::default().fg(Color::Gray)),
    ];
    if let Some(ref msg) = app.status_message {
        spans.push(Span::styled(
            format!("  [{msg}]"),
            Style::default().fg(Color::Yellow),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Shared scrollable body renderer with clamped offset and automatic scrollbar.
pub(crate) fn render_scrollable_body(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    lines: Vec<Line<'static>>,
) {
    render_scrollable_lines(
        frame,
        area,
        &mut app.scroll_offset,
        &mut app.scroll_max,
        lines,
    );
}

pub(crate) fn render_scrollable_lines(
    frame: &mut Frame,
    area: Rect,
    offset: &mut u16,
    max: &mut u16,
    lines: Vec<Line<'static>>,
) {
    let total_lines = lines.len() as u16;
    *max = total_lines.saturating_sub(area.height);
    *offset = (*offset).min(*max);

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((*offset, 0)),
        area,
    );

    if *max > 0 {
        let mut sb_state = ScrollbarState::new(*max as usize).position(*offset as usize);
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight),
            area,
            &mut sb_state,
        );
    }
}

/// Shared `tui-textarea` discussion input renderer (shows attached image pills in its title).
pub(crate) fn render_composer(frame: &mut Frame, area: Rect, app: &mut App, base_title: &str) {
    app.layout.composer_area = Some(area);
    let active = app.is_composing();
    let img_pills: String = app
        .current_images()
        .iter()
        .map(|i| format!("[img: {}]", i.filename()))
        .collect::<Vec<_>>()
        .join(" ");
    let title = if img_pills.is_empty() {
        format!(" {base_title} ")
    } else {
        format!(" {base_title} {img_pills} ")
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(if active {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::DarkGray)
        });
    let cursor_style = if active {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
    };
    let ta = app.current_textarea_mut();
    ta.set_block(block);
    ta.set_cursor_style(cursor_style);
    frame.render_widget(&*ta, area);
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
            images,
        } => {
            client
                .rpc(
                    "board.steer",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "text": text,
                        "images": images,
                    }),
                )
                .await?;
        }
        TuiAction::AskAgent {
            workspace_dir,
            code,
            text,
            images,
        } => {
            client
                .rpc(
                    "board.add_message",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "from": "user",
                        "text": text,
                        "images": images,
                    }),
                )
                .await?;
        }
        TuiAction::AskSection {
            workspace_dir,
            section,
            text,
            images,
        } => {
            client
                .rpc(
                    "board.add_section_message",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "section": section,
                        "from": "user",
                        "text": text,
                        "images": images,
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

async fn fetch_boards(client: &DaemonClient) -> Result<Vec<BoardRecord>, String> {
    let val = client
        .rpc("board.list", serde_json::json!({}))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_value(val).map_err(|e| e.to_string())
}

pub async fn run_tui(
    data_dir: Option<PathBuf>,
    port: Option<u16>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = ensure_daemon(data_dir, port, None).await?;
    let boards = fetch_boards(&client).await.unwrap_or_default();
    let mut app = App::new(boards);

    let (tx, mut rx) = mpsc::channel::<AppEvent>(32);

    // Background SSE listener with reconnect backoff so disconnects self-heal.
    let sse_client = client.clone();
    let sse_tx = tx.clone();
    tokio::spawn(async move {
        let mut backoff = Duration::from_millis(250);
        loop {
            if let Ok(resp) = sse_client
                .http_client()
                .get(format!("{}/events", sse_client.base_url()))
                .bearer_auth(&sse_client.token)
                .send()
                .await
            {
                backoff = Duration::from_millis(250);
                let mut stream = resp.bytes_stream();
                while let Some(Ok(_)) = stream.next().await {
                    if let Ok(boards) = fetch_boards(&sse_client).await {
                        if sse_tx.send(AppEvent::BoardsUpdated(boards)).await.is_err() {
                            return;
                        }
                    }
                }
            }
            if sse_tx.is_closed() {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(2));
        }
    });

    // Panic-safe terminal setup via ratatui::init() / ratatui::restore().
    let mut terminal = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    let _ = execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );

    let mut events = EventStream::new();
    let res: Result<(), Box<dyn std::error::Error + Send + Sync>> = loop {
        terminal.draw(|f| render(f, &mut app))?;

        tokio::select! {
            Some(Ok(evt)) = events.next() => {
                let action = match evt {
                    Event::Key(k) => app.handle_key(k),
                    Event::Mouse(m) => app.handle_mouse(m),
                    Event::Paste(text) => {
                        app.handle_paste(text);
                        None
                    }
                    _ => None,
                };
                if let Some(act) = action {
                    if matches!(act, TuiAction::Quit) {
                        break Ok(());
                    }
                    let act_client = client.clone();
                    let act_tx = tx.clone();
                    tokio::spawn(async move {
                        match execute_action(&act_client, act).await {
                            Ok(_) => {
                                if let Ok(boards) = fetch_boards(&act_client).await {
                                    let _ = act_tx.send(AppEvent::BoardsUpdated(boards)).await;
                                }
                            }
                            Err(e) => {
                                let _ = act_tx.send(AppEvent::ActionError(e.to_string())).await;
                            }
                        }
                    });
                }
            }
            Some(app_evt) = rx.recv() => {
                match app_evt {
                    AppEvent::BoardsUpdated(boards) => app.apply_boards(boards),
                    AppEvent::ActionError(msg) => app.status_message = Some(msg),
                }
            }
        }
    };

    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        DisableMouseCapture,
        DisableBracketedPaste
    );
    ratatui::restore();
    res
}
