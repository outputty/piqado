use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::tui::app::{self, App, Focus};

pub fn render_workspace_header(frame: &mut Frame, area: Rect, app: &mut App) {
    app.layout.project_pill_rect = None;
    app.layout.workspace_tabs.clear();
    app.layout.add_worktree_rect = None;
    app.layout.send_plan_button = None;

    if app.v2.session.is_some() {
        render_v2_session_header(frame, area, app);
        return;
    }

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
            app.focus == Focus::Project && !app.is_composing() && !app.modal.is_discussion();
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
            app.focus == Focus::Worktrees && !app.is_composing() && !app.modal.is_discussion();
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

fn render_v2_session_header(frame: &mut Frame, area: Rect, app: &mut App) {
    let proj_name = app
        .v2
        .project
        .as_ref()
        .map(|p| p.name.as_str())
        .unwrap_or("Project");
    let other_projects = app.v2.projects.len().saturating_sub(1);
    let proj_pill = if other_projects > 0 {
        format!(" ▾ {proj_name} [+{other_projects}] ")
    } else {
        format!(" ▾ {proj_name} ")
    };
    let proj_pill_w = proj_pill.chars().count() as u16;
    app.layout.project_pill_rect = Some(Rect::new(area.x, area.y, proj_pill_w, 1));

    let session = app.v2.session.as_ref();
    let sess_label = session
        .and_then(|s| s.name.as_deref().or(Some(s.id.as_str())))
        .unwrap_or("session");
    let total_sessions = app.v2.sessions.len();
    let sess_idx = session
        .and_then(|cur| app.v2.sessions.iter().position(|s| s.id == cur.id))
        .map(|i| i + 1)
        .unwrap_or(1);
    let sess_pill = if total_sessions > 1 {
        format!(" {sess_label} ({sess_idx}/{total_sessions}) [w/p] ")
    } else {
        format!(" {sess_label} ")
    };
    let is_ro = app.is_readonly();
    let task_title = app
        .v2
        .active_task
        .as_ref()
        .map(|t| t.title.as_str())
        .unwrap_or("No active task");

    let mut spans: Vec<Span<'static>> = vec![
        Span::styled(
            proj_pill,
            Style::default()
                .fg(Color::Black)
                .bg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" → ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            sess_pill,
            Style::default()
                .fg(Color::White)
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];

    if is_ro {
        spans.push(Span::styled(
            " READ-ONLY (disconnected) ",
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        ));
    } else {
        spans.push(Span::styled(
            " ● LIVE ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
    }

    spans.push(Span::styled(" → ", Style::default().fg(Color::DarkGray)));
    spans.push(Span::styled(
        format!(" {task_title} "),
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ));

    if !is_ro {
        if let Some(b) = app.current_board() {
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
            let used: u16 = spans.iter().map(|s| s.content.chars().count() as u16).sum();
            let btn_w = label.chars().count() as u16;
            if area.width > used + btn_w {
                let pad = (area.width - used - btn_w) as usize;
                spans.push(Span::raw(" ".repeat(pad)));
                let btn_x = area.x + area.width - btn_w;
                app.layout.send_plan_button = Some(Rect::new(btn_x, area.y, btn_w, 1));
                spans.push(Span::styled(label, style));
            }
        }
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
