use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

use crate::tui::app::{self, App, Focus};
use crate::tui::components::ui::{centered_rect, render_scrollable_lines};

pub fn render_welcome_screen(frame: &mut Frame, area: Rect, app: &mut App) {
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
