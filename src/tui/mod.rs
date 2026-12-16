pub mod action_log;
pub mod app;
pub mod discussion;
pub mod markdown;
pub mod mermaid;
pub mod question;
pub mod section;
pub mod sidebar;
pub mod summary;

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use base64::Engine as _;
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
use crate::tui::action_log::render_action_log;
use crate::tui::app::{normalize_points, ActivePage, App, Focus, ResizeHandle, TuiAction};
use crate::tui::discussion::render_discussion_window;
use crate::tui::question::{render_answers_modal, render_question_page};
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

    app.layout.body_area = area;
    app.layout.question_page_area = Rect::default();
    app.layout.question_area = None;
    app.layout.answers_area = None;
    app.layout.action_log_area = None;
    app.layout.discussion_window_area = None;
    app.layout.answers_modal_area = None;
    app.layout.answers_modal_option_rows.clear();
    app.layout.answers_modal_composer_area = None;
    app.layout.composer_area = None;
    app.layout.answer_composer_area = None;
    app.layout.resize_handles.clear();

    if app.zoomed && app.focus == Focus::Sidebar {
        app.layout.main_area = Rect::default();
        render_sidebar(frame, area, app);
        render_toolbar(frame, toolbar_area, app);
        capture_and_highlight(frame, app);
        return;
    }

    let collapsed = app.zoomed || app.is_sidebar_collapsed(area.width);
    let workspace_area = if collapsed {
        app.layout.sidebar_area = Rect::default();
        app.layout.sidebar_items.clear();
        area
    } else {
        let max_sw = area.width.saturating_sub(30).max(16);
        let sw = app.sidebar_width.clamp(16, max_sw);
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(sw), Constraint::Min(20)])
            .split(area);
        render_sidebar(frame, chunks[0], app);
        app.layout.resize_handles.push((
            Rect::new(
                chunks[0].x + chunks[0].width.saturating_sub(1),
                area.y,
                2,
                area.height,
            ),
            ResizeHandle::Sidebar,
        ));
        chunks[1]
    };

    app.layout.main_area = workspace_area;

    let Some(record) = app.current_board().cloned() else {
        frame.render_widget(
            Paragraph::new("No active boards yet. Ask a question via MCP to start."),
            workspace_area,
        );
        render_toolbar(frame, toolbar_area, app);
        capture_and_highlight(frame, app);
        return;
    };
    let board = record.to_board();

    if app.zoomed && app.focus == Focus::ActionLog {
        render_action_log(frame, workspace_area, app, &record);
    } else if app.zoomed {
        match app.active_page.clone() {
            ActivePage::Summary => render_summary_page(frame, workspace_area, app, &board),
            ActivePage::Section(sec) => {
                render_section_page(frame, workspace_area, app, &board, &sec)
            }
            ActivePage::Question(code) => {
                render_question_page(frame, workspace_area, app, &board, &code)
            }
        }
    } else {
        let (page_area, log_area) = if workspace_area.width >= 85 {
            let main_pct = app.main_col_pct.clamp(25, 85);
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(main_pct),
                    Constraint::Percentage(100 - main_pct),
                ])
                .split(workspace_area);
            app.layout.resize_handles.push((
                Rect::new(
                    cols[0].x + cols[0].width.saturating_sub(1),
                    workspace_area.y,
                    2,
                    workspace_area.height,
                ),
                ResizeHandle::MainVsLogHorizontal,
            ));
            (cols[0], cols[1])
        } else {
            let max_lh = workspace_area.height.saturating_sub(8).max(4);
            let default_lh = ((record.checkpoints.len() as u16) + 4).clamp(6, 10);
            let log_h = app.action_log_height.unwrap_or(default_lh).clamp(4, max_lh);
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(8), Constraint::Length(log_h)])
                .split(workspace_area);
            app.layout.resize_handles.push((
                Rect::new(
                    workspace_area.x,
                    rows[0].y + rows[0].height.saturating_sub(1),
                    workspace_area.width,
                    2,
                ),
                ResizeHandle::MainVsLogVertical,
            ));
            (rows[0], rows[1])
        };

        match app.active_page.clone() {
            ActivePage::Summary => render_summary_page(frame, page_area, app, &board),
            ActivePage::Section(sec) => render_section_page(frame, page_area, app, &board, &sec),
            ActivePage::Question(code) => {
                render_question_page(frame, page_area, app, &board, &code)
            }
        }
        render_action_log(frame, log_area, app, &record);
    }

    if let Some(handle) = app.active_resize {
        highlight_resize_handle(frame, app, handle);
    }

    if app.discussion_open {
        dim_backdrop(frame);
        render_discussion_window(frame, full, app, &board);
    } else if app.answers_modal_open {
        if let ActivePage::Question(code) = app.active_page.clone() {
            dim_backdrop(frame);
            render_answers_modal(frame, full, app, &board, &code);
        }
    }

    render_toolbar(frame, toolbar_area, app);
    capture_and_highlight(frame, app);
}

/// Highlights the border strip currently being dragged to resize panels.
fn highlight_resize_handle(frame: &mut Frame, app: &App, active: ResizeHandle) {
    let Some(&(rect, _)) = app
        .layout
        .resize_handles
        .iter()
        .find(|&&(_, h)| h == active)
    else {
        return;
    };
    let buf = frame.buffer_mut();
    let max_x = buf.area.x + buf.area.width;
    let max_y = buf.area.y + buf.area.height;
    for y in rect.y..(rect.y + rect.height).min(max_y) {
        for x in rect.x..(rect.x + rect.width).min(max_x) {
            buf[(x, y)].set_style(
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }
}

/// Dims the underlying frame buffer behind the Discussion modal so the background recedes cleanly.
fn dim_backdrop(frame: &mut Frame) {
    let buf = frame.buffer_mut();
    let area = buf.area;
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            let cell = &mut buf[(x, y)];
            cell.set_style(
                Style::default()
                    .fg(Color::Rgb(60, 60, 68))
                    .bg(Color::Reset)
                    .add_modifier(Modifier::DIM),
            );
        }
    }
}

fn capture_and_highlight(frame: &mut Frame, app: &mut App) {
    let buf = frame.buffer_mut();
    let w = buf.area.width;
    let h = buf.area.height;
    let mut screen = Vec::with_capacity(h as usize);
    for y in 0..h {
        let mut row = Vec::with_capacity(w as usize);
        for x in 0..w {
            let ch = buf[(x, y)].symbol().chars().next().unwrap_or(' ');
            row.push(ch);
        }
        screen.push(row);
    }
    app.last_screen = screen;

    if let Some(sel) = app.selection {
        let ((sx, sy), (ex, ey)) = normalize_points(sel.start, sel.end);
        let b = sel.bounds;
        let min_y = sy.max(b.y).min(h.saturating_sub(1));
        let max_y = ey
            .min(b.y + b.height.saturating_sub(1))
            .min(h.saturating_sub(1));
        for y in min_y..=max_y {
            let c_start = if y == min_y { sx.max(b.x) } else { b.x };
            let c_end = if y == max_y {
                ex.min(b.x + b.width.saturating_sub(1))
            } else {
                b.x + b.width.saturating_sub(1)
            };
            for x in c_start..=c_end.min(w.saturating_sub(1)) {
                buf[(x, y)].set_style(Style::default().add_modifier(Modifier::REVERSED));
            }
        }
    }
}

fn render_workspace_header(frame: &mut Frame, area: Rect, app: &mut App) {
    app.layout.workspace_tabs.clear();
    app.layout.send_plan_button = None;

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
    } else if let Some(b) = app.current_board() {
        let dirty = b.has_unsent_changes();
        let btn_label = if dirty {
            " ● Send Plan (S) "
        } else {
            " ✓ Plan Sent (S) "
        };
        let btn_w = btn_label.chars().count() as u16;
        let btn_style = if dirty {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Black).bg(Color::DarkGray)
        };
        let used = x.saturating_sub(area.x);
        if area.width > used + btn_w + 1 {
            let pad = (area.width - used - btn_w) as usize;
            spans.push(Span::raw(" ".repeat(pad)));
            let btn_x = area.x + area.width - btn_w;
            app.layout.send_plan_button = Some(Rect::new(btn_x, area.y, btn_w, 1));
            spans.push(Span::styled(btn_label, btn_style));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_toolbar(frame: &mut Frame, area: Rect, app: &App) {
    let (badge, tips) = if app.discussion_open {
        (
            " DISCUSSION ",
            " Enter send • Shift+Enter newline • Drop image • Ctrl+x clear images • Shift+↑↓ scroll • Esc close",
        )
    } else if app.answers_modal_open && app.is_composing() {
        (
            " ANSWER ",
            " Enter submit • Shift+Enter newline • Ctrl+s send plan • Esc back",
        )
    } else if app.answers_modal_open {
        (
            " ANSWERS ",
            " ↑↓ move • Space/Enter/1-9 select • n freeform • Shift+↑↓/PgUp/PgDn scroll • y copy • Esc/e close",
        )
    } else if app.is_composing() {
        (
            " ANSWER ",
            " Enter submit • Shift+Enter newline • Ctrl+s send plan • Esc back",
        )
    } else if app.zoomed {
        (
            " ZOOMED ",
            " z/Esc restore • Shift+↑↓ scroll • y/drag copy • Tab panel • i discussion • S send plan • q quit",
        )
    } else if app.focus == Focus::ActionLog {
        (
            " ACTION LOG ",
            " ↑↓ select checkpoint • Enter/r revert • Shift+↑↓ scroll • y/drag copy • Tab panel • i discussion • S send plan • q quit",
        )
    } else {
        (
            " NORMAL ",
            " ↑↓ move • Space/Enter select • n freeform • e details • S send plan • i discussion • y/drag copy • Tab panel • z zoom • q quit",
        )
    };
    let badge_style = if app.discussion_open || app.is_composing() {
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

pub(crate) fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    let horiz = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1]);
    horiz[1]
}

pub(crate) fn wrapped_line_rows(line: &Line<'_>, width: usize) -> usize {
    line.width().max(1).div_ceil(width.max(1))
}

pub(crate) fn render_scrollable_lines(
    frame: &mut Frame,
    area: Rect,
    offset: &mut u16,
    max: &mut u16,
    lines: Vec<Line<'static>>,
) {
    let w = area.width.max(1) as usize;
    let total_lines: u16 = lines.iter().map(|l| wrapped_line_rows(l, w)).sum::<usize>() as u16;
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

/// Shared `tui-textarea` input renderer (auto-expands 1..=5 lines then scrolls; shows image pills).
pub(crate) fn render_composer(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    draft_key: &str,
    base_title: &str,
    active: bool,
) {
    app.layout.composer_area = Some(area);
    let img_pills: String = app
        .images_for(draft_key)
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
    let ta = app.textarea_mut_for(draft_key);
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
        TuiAction::RevertCheckpoint { workspace_dir, seq } => {
            client
                .rpc(
                    "board.revert_checkpoint",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "seq": seq,
                    }),
                )
                .await?;
        }
        TuiAction::SendPlan { workspace_dir } => {
            client
                .rpc(
                    "board.send_plan",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                    }),
                )
                .await?;
        }
        TuiAction::CopyText(text) => {
            copy_to_clipboard(&text);
        }
    }
    Ok(false)
}

/// Copies `text` to the terminal clipboard via OSC 52 and opportunistically mirrors to a system
/// clipboard helper (`wl-copy`, `xclip`, or `pbcopy`) when available.
fn copy_to_clipboard(text: &str) {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let mut stdout = io::stdout();
    let _ = write!(stdout, "\x1b]52;c;{encoded}\x07");
    let _ = stdout.flush();

    for (cmd, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("pbcopy", &[][..]),
    ] {
        if let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            break;
        }
    }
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
