use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

use crate::store::BoardRecord;
use crate::tui::app::{App, Focus};
use crate::tui::components::ui::render_scrollable;

/// Renders the always-visible workspace-level append-only Action Log (event/checkpoint timeline).
pub fn render_action_log(frame: &mut Frame, area: Rect, app: &mut App, record: &BoardRecord) {
    app.layout.action_log_area = Some(area);
    app.layout.checkpoint_rows.clear();
    app.layout.revert_button = None;

    let is_focused =
        app.focus == Focus::ActionLog && !app.is_composing() && !app.modal.is_discussion();
    let border = if is_focused {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let count = record.checkpoints.len();
    let title = if app.zoomed && app.focus == Focus::ActionLog {
        format!(" Action Log ({count}) [zoomed - z/Esc] ")
    } else {
        format!(" Action Log ({count}) ")
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .padding(Padding::new(1, 1, 0, 0))
        .border_style(Style::default().fg(border));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height == 0 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);

    let list_area = chunks[0];
    let footer_area = chunks[1];

    // Clamp selected checkpoint index to valid range (default to latest when out of range).
    if !record.checkpoints.is_empty() && app.selected_checkpoint >= record.checkpoints.len() {
        app.selected_checkpoint = record.checkpoints.len() - 1;
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    for (idx, cp) in record.checkpoints.iter().enumerate() {
        let selected = idx == app.selected_checkpoint;
        let cursor = if selected && is_focused { "▸" } else { " " };
        let time_short = cp
            .created_at
            .split('T')
            .nth(1)
            .and_then(|t| t.get(0..8))
            .unwrap_or("");
        let kind_color = match cp.kind.as_str() {
            "answer" => Color::Green,
            "send_plan" => Color::Yellow,
            "revert" => Color::Magenta,
            "withdraw" => Color::Red,
            "initial" => Color::DarkGray,
            _ => Color::Cyan,
        };
        let row_style = if selected && is_focused {
            Style::default()
                .fg(Color::White)
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD)
        } else if selected {
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{cursor}#{:<2} ", cp.seq),
                Style::default().fg(kind_color),
            ),
            Span::styled(
                format!("{time_short} "),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(cp.summary.clone(), row_style),
        ]));
    }

    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "No submissions yet. Press S to send plan or i to steer.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let mut log_scroll = app.action_log_scroll();
    render_scrollable(frame, list_area, &mut log_scroll, lines);
    app.set_action_log_scroll(log_scroll);

    // Record clickable checkpoint rows relative to scroll offset.
    let scroll = log_scroll.offset as usize;
    for (idx, cp) in record.checkpoints.iter().enumerate() {
        if idx >= scroll {
            let rel_y = (idx - scroll) as u16;
            if rel_y < list_area.height {
                app.layout.checkpoint_rows.push((
                    Rect::new(list_area.x, list_area.y + rel_y, list_area.width, 1),
                    cp.seq,
                ));
            }
        }
    }

    // Footer with clickable [Revert #N] button
    if let Some(cp) = record.checkpoints.get(app.selected_checkpoint) {
        let btn = format!("[Revert to #{}]", cp.seq);
        let btn_w = btn.chars().count() as u16;
        app.layout.revert_button = Some(Rect::new(
            footer_area.x,
            footer_area.y,
            btn_w.min(footer_area.width),
            1,
        ));
        let line = Line::from(vec![
            Span::styled(
                btn,
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  (r/Enter to preview)",
                Style::default().fg(Color::DarkGray),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), footer_area);
    } else {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Append-only workspace timeline",
                Style::default().fg(Color::DarkGray),
            ))),
            footer_area,
        );
    }
}
