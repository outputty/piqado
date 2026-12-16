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
use std::path::PathBuf;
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
    Block, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
    Wrap,
};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::board::AnswerBy;
use crate::daemon::{ensure_daemon, DaemonClient};
use crate::store::BoardRecord;
use crate::tui::action_log::{render_action_log, render_revert_modal};
use crate::tui::app::{normalize_points, ActivePage, App, Focus, ResizeHandle, TuiAction};
use crate::tui::discussion::render_discussion_window;
use crate::tui::question::{render_answers_modal, render_question_page};
use crate::tui::section::render_section_page;
use crate::tui::sidebar::render_sidebar;
use crate::tui::summary::render_summary_page;

/// Asynchronous events delivered into the TUI loop without blocking redraws.
enum AppEvent {
    BoardsUpdated(Vec<BoardRecord>),
    WorkspaceFocused {
        boards: Vec<BoardRecord>,
        workspace_key: String,
        code: Option<String>,
    },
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
    app.layout.project_picker_area = None;
    app.layout.revert_modal_area = None;
    app.layout.revert_confirm_button = None;
    app.layout.revert_cancel_button = None;
    app.layout.answers_modal_option_rows.clear();
    app.layout.answers_modal_composer_area = None;
    app.layout.project_picker_rows.clear();
    app.layout.welcome_area = None;
    app.layout.welcome_rows.clear();
    app.layout.composer_area = None;
    app.layout.answer_composer_area = None;
    app.layout.resize_handles.clear();
    app.layout.url_links.clear();

    if app.is_welcome_screen() {
        app.layout.sidebar_area = Rect::default();
        app.layout.sidebar_items.clear();
        app.layout.main_area = area;
        render_welcome_screen(frame, area, app);
        if app.project_picker_open {
            dim_backdrop(frame);
            render_project_picker(frame, full, app);
        }
        render_toolbar(frame, toolbar_area, app);
        capture_and_highlight(frame, app);
        return;
    }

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

    if let Some(seq) = app.revert_modal_seq {
        dim_backdrop(frame);
        render_revert_modal(frame, full, app, &record, seq);
    } else if app.project_picker_open {
        dim_backdrop(frame);
        render_project_picker(frame, full, app);
    } else if app.discussion_open {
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
    app.layout.project_pill_rect = None;
    app.layout.workspace_tabs.clear();
    app.layout.add_worktree_rect = None;
    app.layout.send_plan_button = None;

    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut x = area.x;
    if app.boards.is_empty() {
        spans.push(Span::styled(
            " No active projects",
            Style::default().fg(Color::DarkGray),
        ));
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }

    let groups = app.projects();
    let active_proj_name = app.active_project_name().unwrap_or_default();
    let other_projects = groups.len().saturating_sub(1);
    let active_group = groups
        .iter()
        .find(|g| g.name == active_proj_name)
        .or_else(|| groups.first());

    // Right-side Send Plan button width reservation (hidden on Welcome screen)
    let send_btn = if app.is_welcome_screen() {
        None
    } else {
        app.current_board().map(|b| {
            let dirty = b.has_unsent_changes();
            let label = if dirty {
                " ● Send Plan (S) "
            } else {
                " ✓ Plan Sent (S) "
            };
            let style = if dirty {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Black).bg(Color::DarkGray)
            };
            (label, label.chars().count() as u16, style)
        })
    };
    let right_reserved = send_btn.map(|(_, w, _)| w + 1).unwrap_or(0);
    let max_left_x = area.x + area.width.saturating_sub(right_reserved);

    if let Some(group) = active_group {
        let proj_focused =
            app.focus == Focus::Project && !app.is_composing() && !app.discussion_open;
        let arrow = if proj_focused { "▸" } else { "▾" };
        let proj_label = match (group.open_count > 0, other_projects > 0) {
            (true, true) => format!(
                " {arrow} {} ({}) [+{}] ",
                group.name, group.open_count, other_projects
            ),
            (true, false) => format!(" {arrow} {} ({}) ", group.name, group.open_count),
            (false, true) => format!(" {arrow} {} [+{}] ", group.name, other_projects),
            (false, false) => format!(" {arrow} {} ", group.name),
        };
        let pw = proj_label.chars().count() as u16;
        if x + pw <= max_left_x {
            app.layout.project_pill_rect = Some(Rect::new(x, area.y, pw, 1));
            x = x.saturating_add(pw);
            let proj_style = if proj_focused {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Magenta)
                    .add_modifier(Modifier::BOLD)
            };
            spans.push(Span::styled(proj_label, proj_style));
            spans.push(Span::styled(" │ ", Style::default().fg(Color::DarkGray)));
            x = x.saturating_add(3);
        }

        let open_ws = app.open_worktrees_for_active_project();
        let wt_focused =
            app.focus == Focus::Worktrees && !app.is_composing() && !app.discussion_open;
        let mut hidden_ws = 0usize;
        for ws in &open_ws {
            let rel = app::format_relative_time(&ws.updated_at);
            let is_active = ws.board_idx == app.active_workspace_idx;
            let prefix = if is_active && wt_focused { "▸ " } else { "" };
            let count_part = if ws.open_count > 0 {
                format!(" ({})", ws.open_count)
            } else {
                String::new()
            };
            let ts_part = if rel.is_empty() {
                String::new()
            } else {
                format!(" · {rel}")
            };
            let ws_label = format!(" {prefix}{}{count_part}{ts_part} ", ws.name);
            let w = ws_label.chars().count() as u16;
            if x + w + 1 > max_left_x {
                hidden_ws += 1;
                continue;
            }
            app.layout
                .workspace_tabs
                .push((Rect::new(x, area.y, w, 1), ws.board_idx));
            x = x.saturating_add(w + 1);

            if is_active {
                let bg = if wt_focused {
                    Color::Yellow
                } else {
                    Color::Cyan
                };
                spans.push(Span::styled(
                    ws_label,
                    Style::default()
                        .fg(Color::Black)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ));
            } else {
                let name_part = format!(" {}{count_part}", ws.name);
                spans.push(Span::styled(name_part, Style::default().fg(Color::White)));
                if !ts_part.is_empty() {
                    spans.push(Span::styled(ts_part, Style::default().fg(Color::DarkGray)));
                }
                spans.push(Span::raw(" "));
            }
            spans.push(Span::raw(" "));
        }
        if hidden_ws > 0 {
            let more = format!("+{hidden_ws} ");
            let mw = more.chars().count() as u16;
            if x + mw <= max_left_x {
                spans.push(Span::styled(more, Style::default().fg(Color::DarkGray)));
                x = x.saturating_add(mw);
            }
        }
        if !open_ws.is_empty() && group.workspaces.len() > open_ws.len() {
            let add_label = " + ";
            let aw = add_label.chars().count() as u16;
            if x + aw <= max_left_x {
                app.layout.add_worktree_rect = Some(Rect::new(x, area.y, aw, 1));
                x = x.saturating_add(aw);
                spans.push(Span::styled(
                    add_label,
                    Style::default().fg(Color::DarkGray),
                ));
            }
        }
    }

    if let Some((btn_label, btn_w, btn_style)) = send_btn {
        let used = x.saturating_sub(area.x);
        if area.width > used + btn_w {
            let pad = (area.width - used - btn_w) as usize;
            spans.push(Span::raw(" ".repeat(pad)));
            let btn_x = area.x + area.width - btn_w;
            app.layout.send_plan_button = Some(Rect::new(btn_x, area.y, btn_w, 1));
            spans.push(Span::styled(btn_label, btn_style));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_project_picker(frame: &mut Frame, full: Rect, app: &mut App) {
    app.layout.project_picker_area = None;
    app.layout.project_picker_rows.clear();

    let win = centered_rect(72, 72, full);
    app.layout.project_picker_area = Some(win);
    frame.render_widget(Clear, win);

    let block = Block::default()
        .title(Line::from(Span::styled(
            " Projects  [Type to filter • ↑↓ move • Enter select • Esc close] ",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .padding(Padding::new(1, 1, 1, 0))
        .border_style(Style::default().fg(Color::Magenta));
    let inner = block.inner(win);
    frame.render_widget(block, win);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Min(3),
        ])
        .split(inner);

    let filter_area = chunks[0];
    let list_area = chunks[2];

    let filter_line = if app.project_picker_query.is_empty() {
        Line::from(vec![
            Span::styled("Filter: ", Style::default().fg(Color::Magenta)),
            Span::styled("Type project name...", Style::default().fg(Color::DarkGray)),
        ])
    } else {
        Line::from(vec![
            Span::styled("Filter: ", Style::default().fg(Color::Magenta)),
            Span::styled(
                format!("{}█", app.project_picker_query),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    };
    frame.render_widget(
        Paragraph::new(filter_line).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        ),
        filter_area,
    );

    let active_proj = app.active_project_name().unwrap_or_default();
    let groups = app.filtered_projects();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut row_hits: Vec<(usize, String)> = Vec::new();
    let mut selected_line_idx = 0usize;

    for (idx, group) in groups.iter().enumerate() {
        let is_selected = idx == app.project_picker_selected;
        let is_active = group.name == active_proj;
        if is_selected {
            selected_line_idx = lines.len();
        }
        let cursor = if is_selected { "▸" } else { " " };
        let active_dot = if is_active { "●" } else { " " };
        let wt_count = group.workspaces.len();
        let wt_word = if wt_count == 1 {
            "worktree"
        } else {
            "worktrees"
        };
        let meta = if group.open_count > 0 {
            format!("  ({wt_count} {wt_word} • {} open)", group.open_count)
        } else {
            format!("  ({wt_count} {wt_word})")
        };
        let rel = app::format_relative_time(&group.updated_at);
        let ts_tag = if rel.is_empty() {
            String::new()
        } else {
            format!("  · {rel}")
        };
        let style = if is_selected {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else if is_active {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        row_hits.push((lines.len(), group.name.clone()));
        lines.push(Line::from(vec![
            Span::styled(format!(" {cursor} {active_dot} {}", group.name), style),
            Span::styled(meta, Style::default().fg(Color::DarkGray)),
            Span::styled(ts_tag, Style::default().fg(Color::DarkGray)),
        ]));
    }

    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "No matching projects.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let target = selected_line_idx as u16;
        let view_h = list_area.height;
        if target < app.project_picker_scroll {
            app.project_picker_scroll = target;
        } else if target >= app.project_picker_scroll.saturating_add(view_h) {
            app.project_picker_scroll = target.saturating_sub(view_h.saturating_sub(1));
        }
    }

    render_scrollable_lines(
        frame,
        list_area,
        &mut app.project_picker_scroll,
        &mut app.project_picker_scroll_max,
        lines,
    );

    let scroll = app.project_picker_scroll as usize;
    for (line_idx, project_name) in row_hits {
        if line_idx >= scroll {
            let rel_y = (line_idx - scroll) as u16;
            if rel_y < list_area.height {
                app.layout.project_picker_rows.push((
                    Rect::new(list_area.x, list_area.y + rel_y, list_area.width, 1),
                    project_name,
                ));
            }
        }
    }
}

fn render_welcome_screen(frame: &mut Frame, area: Rect, app: &mut App) {
    let proj_name = app
        .active_project_name()
        .unwrap_or_else(|| "Project".into());
    let worktrees = app.active_project_worktrees();

    let card = centered_rect(64, 68, area);
    app.layout.welcome_area = Some(card);

    let border_color = if app.focus != Focus::Project {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let block = Block::default()
        .title(Line::from(Span::styled(
            format!(" {proj_name} — Select a Worktree "),
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 1))
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(card);
    frame.render_widget(block, card);

    if worktrees.is_empty() {
        frame.render_widget(
            Paragraph::new("No worktrees available for this project yet.")
                .style(Style::default().fg(Color::DarkGray)),
            inner,
        );
        return;
    }

    if app.welcome_selected >= worktrees.len() {
        app.welcome_selected = worktrees.len().saturating_sub(1);
    }

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(Span::styled(
            format!("No open worktrees in {proj_name}."),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            "Choose a worktree to open (sorted by recent activity):",
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(""),
    ];

    let mut row_hits: Vec<(usize, usize)> = Vec::new();
    let mut selected_line_idx = 0usize;

    for (idx, wt) in worktrees.iter().enumerate() {
        let is_selected = idx == app.welcome_selected;
        if is_selected {
            selected_line_idx = lines.len();
        }
        let cursor = if is_selected { "▸" } else { " " };
        let num = idx + 1;
        let open_tag = if wt.open_count > 0 {
            format!("  ({} open)", wt.open_count)
        } else {
            "  (0 open)".to_string()
        };
        let rel = app::format_relative_time(&wt.updated_at);
        let ts_tag = if rel.is_empty() {
            String::new()
        } else {
            format!("  · {rel}")
        };
        let name_style = if is_selected {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        row_hits.push((lines.len(), wt.board_idx));
        lines.push(Line::from(vec![
            Span::styled(format!("{cursor} {num}. {}", wt.name), name_style),
            Span::styled(open_tag, Style::default().fg(Color::Gray)),
            Span::styled(ts_tag, Style::default().fg(Color::DarkGray)),
        ]));
    }

    let target = selected_line_idx as u16;
    let view_h = inner.height;
    if target < app.welcome_scroll {
        app.welcome_scroll = target;
    } else if target >= app.welcome_scroll.saturating_add(view_h) {
        app.welcome_scroll = target.saturating_sub(view_h.saturating_sub(1));
    }

    render_scrollable_lines(
        frame,
        inner,
        &mut app.welcome_scroll,
        &mut app.welcome_scroll_max,
        lines,
    );

    let scroll = app.welcome_scroll as usize;
    for (line_idx, board_idx) in row_hits {
        if line_idx >= scroll {
            let rel_y = (line_idx - scroll) as u16;
            if rel_y < inner.height {
                app.layout.welcome_rows.push((
                    Rect::new(inner.x, inner.y + rel_y, inner.width, 1),
                    board_idx,
                ));
            }
        }
    }
}

fn render_toolbar(frame: &mut Frame, area: Rect, app: &App) {
    let (badge, tips) = if app.revert_modal_seq.is_some() {
        (
            " REVERT ",
            " Enter/y confirm revert • ↑↓/jk scroll diff • Esc/n cancel",
        )
    } else if app.project_picker_open {
        (
            " PROJECTS ",
            " Type to filter • ↑↓/Tab move • Enter select • Esc close",
        )
    } else if app.discussion_open {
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
    } else if app.is_welcome_screen() && app.focus != Focus::Project {
        (
            " WELCOME ",
            " ↑↓ move • Enter/Space/1-9/click open worktree • p projects • Tab header • q quit",
        )
    } else if app.focus == Focus::Project {
        (
            " PROJECT ",
            " Enter/Space/↓ switch project • Tab next • w switch worktree • S send plan • q quit",
        )
    } else if app.focus == Focus::Worktrees {
        (
            " WORKTREES ",
            " ←→/Space switch worktree • o open more • x close tab • Enter/↓ enter board • p projects • q quit",
        )
    } else if app.focus == Focus::ActionLog {
        (
            " ACTION LOG ",
            " ↑↓ select checkpoint • Enter/r revert • Shift+↑↓ scroll • y/drag copy • Tab panel • i discussion • S send plan • q quit",
        )
    } else {
        (
            " NORMAL ",
            " ↑↓ move • Space/Enter select • n freeform • e details • p projects • w workspace • S send plan • i discussion • q quit",
        )
    };
    let badge_style = if app.revert_modal_seq.is_some() || app.project_picker_open {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Magenta)
            .add_modifier(Modifier::BOLD)
    } else if app.discussion_open || app.is_composing() {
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

/// Ensures a single blank separator line precedes a new section when `lines` is non-empty.
pub(crate) fn push_blank_if_needed(lines: &mut Vec<Line<'static>>) {
    if lines
        .last()
        .is_some_and(|l| !l.spans.is_empty() && !l.to_string().trim().is_empty())
    {
        lines.push(Line::from(""));
    }
}

/// Appends a left-aligned markdown section: blank separator, bold header, and markdown body.
pub(crate) fn push_markdown_section(
    lines: &mut Vec<Line<'static>>,
    title: &str,
    header_color: Color,
    markdown: &str,
    show_raw_mermaid: bool,
    max_width: Option<usize>,
) {
    push_blank_if_needed(lines);
    lines.push(Line::from(Span::styled(
        title.to_string(),
        Style::default()
            .fg(header_color)
            .add_modifier(Modifier::BOLD),
    )));
    lines.extend(crate::tui::markdown::render_markdown_with_width(
        markdown,
        show_raw_mermaid,
        max_width,
    ));
    push_blank_if_needed(lines);
}

/// Appends a left-aligned code section: blank separator, bold header, and highlighted code block.
pub(crate) fn push_code_section(
    lines: &mut Vec<Line<'static>>,
    title: &str,
    header_color: Color,
    code: &str,
    lang: Option<&str>,
) {
    push_blank_if_needed(lines);
    lines.push(Line::from(Span::styled(
        title.to_string(),
        Style::default()
            .fg(header_color)
            .add_modifier(Modifier::BOLD),
    )));
    lines.extend(crate::tui::markdown::highlight_code(code, lang));
    push_blank_if_needed(lines);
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
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("┃")
                .track_style(
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::DIM),
                )
                .thumb_style(Style::default().fg(Color::DarkGray)),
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
        TuiAction::PickDiscussionChoice {
            workspace_dir,
            index,
            choice,
        } => {
            client
                .rpc(
                    "board.pick_discussion_choice",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "index": index,
                        "choice": choice,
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
        TuiAction::OpenUrl(url) => {
            open_url(&url);
        }
    }
    Ok(false)
}

/// Opens an `http://` or `https://` URL in the user's default browser without blocking the TUI.
fn open_url(url: &str) {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("open", &[url])];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("cmd", &["/C", "start", "", url])];
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let candidates: &[(&str, &[&str])] = &[("xdg-open", &[url]), ("gio", &["open", url])];

    for (cmd, args) in candidates {
        if Command::new(cmd)
            .args(*args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            break;
        }
    }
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
                let mut sse_buf = String::new();
                while let Some(Ok(chunk)) = stream.next().await {
                    sse_buf.push_str(&String::from_utf8_lossy(&chunk));
                    let mut focus_target: Option<(String, Option<String>)> = None;
                    let mut saw_event = false;
                    while let Some(sep) = sse_buf.find("\n\n") {
                        let frame_str = sse_buf[..sep].to_string();
                        sse_buf.drain(..sep + 2);
                        let mut event_name = String::new();
                        let mut data_lines = Vec::new();
                        for line in frame_str.lines() {
                            if let Some(ev) = line.strip_prefix("event:") {
                                event_name = ev.trim().to_string();
                            } else if let Some(d) = line.strip_prefix("data:") {
                                data_lines.push(d.trim());
                            }
                        }
                        if data_lines.is_empty() && event_name.is_empty() {
                            continue;
                        }
                        saw_event = true;
                        let payload = data_lines.join("\n");
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&payload) {
                            let kind = val
                                .get("kind")
                                .and_then(|v| v.as_str())
                                .unwrap_or(event_name.as_str());
                            if kind == "workspace_focused" {
                                let ws_key = val
                                    .get("workspace_key")
                                    .and_then(|v| v.as_str())
                                    .or_else(|| {
                                        val.get("data")
                                            .and_then(|d| d.get("workspace_key"))
                                            .and_then(|v| v.as_str())
                                    });
                                let code = val
                                    .get("data")
                                    .and_then(|d| d.get("code"))
                                    .and_then(|v| v.as_str())
                                    .map(ToString::to_string);
                                if let Some(key) = ws_key {
                                    focus_target = Some((key.to_string(), code));
                                }
                            }
                        }
                    }
                    if saw_event {
                        if let Ok(boards) = fetch_boards(&sse_client).await {
                            let evt = if let Some((workspace_key, code)) = focus_target {
                                AppEvent::WorkspaceFocused {
                                    boards,
                                    workspace_key,
                                    code,
                                }
                            } else {
                                AppEvent::BoardsUpdated(boards)
                            };
                            if sse_tx.send(evt).await.is_err() {
                                return;
                            }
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
    let mut anim_interval = tokio::time::interval(Duration::from_millis(350));
    anim_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let res: Result<(), Box<dyn std::error::Error + Send + Sync>> = loop {
        terminal.draw(|f| render(f, &mut app))?;

        tokio::select! {
            _ = anim_interval.tick(), if app.is_discussion_replying() => {
                app.anim_tick = app.anim_tick.wrapping_add(1);
            }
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
                    AppEvent::WorkspaceFocused {
                        boards,
                        workspace_key,
                        code,
                    } => app.focus_workspace(boards, &workspace_key, code.as_deref()),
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
