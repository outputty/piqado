use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::tui::app::{self, App};
use crate::tui::components::ui::{centered_rect, render_scrollable, ScrollState};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectPickerState {
    pub query: String,
    pub selected: usize,
    pub scroll: ScrollState,
}

pub fn render_project_picker(frame: &mut Frame, full: Rect, app: &mut App) {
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

    let (query, selected, mut scroll_state) = match &app.modal {
        crate::tui::components::modals::ActiveModal::ProjectPicker(st) => {
            (st.query.clone(), st.selected, st.scroll)
        }
        _ => return,
    };

    let filter_line = if query.is_empty() {
        Line::from(vec![
            Span::styled("Filter: ", Style::default().fg(Color::Magenta)),
            Span::styled("Type project name...", Style::default().fg(Color::DarkGray)),
        ])
    } else {
        Line::from(vec![
            Span::styled("Filter: ", Style::default().fg(Color::Magenta)),
            Span::styled(
                format!("{query}█"),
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
        let is_selected = idx == selected;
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
        if target < scroll_state.offset {
            scroll_state.offset = target;
        } else if target >= scroll_state.offset.saturating_add(view_h) {
            scroll_state.offset = target.saturating_sub(view_h.saturating_sub(1));
        }
    }

    render_scrollable(frame, list_area, &mut scroll_state, lines);

    if let crate::tui::components::modals::ActiveModal::ProjectPicker(st) = &mut app.modal {
        st.scroll = scroll_state;
    }

    let scroll = scroll_state.offset as usize;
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
