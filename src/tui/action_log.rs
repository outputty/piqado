use std::collections::HashMap;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::store::{BoardRecord, Checkpoint};
use crate::tui::app::{App, Focus};
use crate::tui::{centered_rect, render_scrollable_lines};

/// Renders the always-visible workspace-level append-only Action Log (event/checkpoint timeline).
pub fn render_action_log(frame: &mut Frame, area: Rect, app: &mut App, record: &BoardRecord) {
    app.layout.action_log_area = Some(area);
    app.layout.checkpoint_rows.clear();
    app.layout.revert_button = None;

    let is_focused = app.focus == Focus::ActionLog && !app.is_composing() && !app.discussion_open;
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

    render_scrollable_lines(
        frame,
        list_area,
        &mut app.action_log_scroll,
        &mut app.action_log_scroll_max,
        lines,
    );

    // Record clickable checkpoint rows relative to scroll offset.
    let scroll = app.action_log_scroll as usize;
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

/// Renders the Revert Confirmation modal showing the exact diff between the current workspace
/// state and the target checkpoint snapshot before the user confirms reverting.
pub fn render_revert_modal(
    frame: &mut Frame,
    full: Rect,
    app: &mut App,
    record: &BoardRecord,
    seq: i32,
) {
    app.layout.revert_modal_area = None;
    app.layout.revert_confirm_button = None;
    app.layout.revert_cancel_button = None;

    let Some(cp) = record.checkpoints.iter().find(|c| c.seq == seq) else {
        return;
    };

    let win = centered_rect(76, 72, full);
    app.layout.revert_modal_area = Some(win);
    frame.render_widget(Clear, win);

    let title = format!(
        " Confirm Revert to #{} — {}  [Enter/y confirm • Esc cancel] ",
        cp.seq, cp.summary
    );
    let block = Block::default()
        .title(Line::from(Span::styled(
            title,
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 1))
        .border_style(Style::default().fg(Color::Magenta));
    let inner = block.inner(win);
    frame.render_widget(block, win);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);
    let body_area = chunks[0];
    let btn_area = chunks[2];

    let diff_lines = build_revert_diff_lines(record, cp);
    render_scrollable_lines(
        frame,
        body_area,
        &mut app.revert_modal_scroll,
        &mut app.revert_modal_scroll_max,
        diff_lines,
    );

    let confirm_lbl = " [Confirm Revert (Enter/y)] ";
    let cancel_lbl = " [Cancel (Esc)] ";
    let cw = confirm_lbl.chars().count() as u16;
    let xw = cancel_lbl.chars().count() as u16;
    app.layout.revert_confirm_button =
        Some(Rect::new(btn_area.x, btn_area.y, cw.min(btn_area.width), 1));
    let cancel_x = btn_area.x.saturating_add(cw + 2);
    if cancel_x < btn_area.x + btn_area.width {
        app.layout.revert_cancel_button = Some(Rect::new(
            cancel_x,
            btn_area.y,
            xw.min(btn_area.x + btn_area.width - cancel_x),
            1,
        ));
    }
    let btn_line = Line::from(vec![
        Span::styled(
            confirm_lbl,
            Style::default()
                .fg(Color::Black)
                .bg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            cancel_lbl,
            Style::default().fg(Color::Black).bg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(btn_line), btn_area);
}

fn build_revert_diff_lines(record: &BoardRecord, cp: &Checkpoint) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled("Target checkpoint: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("#{} [{}] {}", cp.seq, cp.kind, cp.summary),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            format!("Created at: {}", cp.created_at),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(""),
    ];

    let Some(ref target) = cp.snapshot else {
        lines.push(Line::from(Span::styled(
            "Snapshot preview unavailable for this checkpoint.",
            Style::default().fg(Color::Yellow),
        )));
        return lines;
    };

    let mut changes = 0usize;

    let cur_qs: HashMap<&str, &crate::board::Question> = record
        .questions
        .iter()
        .map(|q| (q.code.as_str(), q))
        .collect();
    let tgt_qs: HashMap<&str, &crate::board::Question> = target
        .questions
        .iter()
        .map(|q| (q.code.as_str(), q))
        .collect();

    lines.push(Line::from(Span::styled(
        "Changes that will be applied:",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    // Questions in current board that will be removed or modified
    for q in &record.questions {
        match tgt_qs.get(q.code.as_str()) {
            None => {
                changes += 1;
                lines.push(Line::from(Span::styled(
                    format!("- {}: {} (question will be removed)", q.code, q.question),
                    Style::default().fg(Color::Red),
                )));
            }
            Some(tq) => {
                if q.answer != tq.answer || q.status != tq.status || q.notes != tq.notes {
                    changes += 1;
                    let from_str = q
                        .answer
                        .as_deref()
                        .map(|a| format!("\"{a}\""))
                        .unwrap_or_else(|| "(unanswered)".to_string());
                    let to_str = tq
                        .answer
                        .as_deref()
                        .map(|a| format!("\"{a}\""))
                        .unwrap_or_else(|| "(unanswered)".to_string());
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("~ {}: ", q.code),
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(from_str, Style::default().fg(Color::Red)),
                        Span::styled("  →  ", Style::default().fg(Color::DarkGray)),
                        Span::styled(to_str, Style::default().fg(Color::Green)),
                    ]));
                    if q.notes != tq.notes {
                        let fn_str = q.notes.as_deref().unwrap_or("(none)");
                        let tn_str = tq.notes.as_deref().unwrap_or("(none)");
                        lines.push(Line::from(Span::styled(
                            format!("    notes: {fn_str} → {tn_str}"),
                            Style::default().fg(Color::Gray),
                        )));
                    }
                }
            }
        }
    }

    // Questions in target checkpoint that are missing from current board
    for tq in &target.questions {
        if !cur_qs.contains_key(tq.code.as_str()) {
            changes += 1;
            let ans = tq
                .answer
                .as_deref()
                .map(|a| format!(" [{a}]"))
                .unwrap_or_default();
            lines.push(Line::from(Span::styled(
                format!("+ {}: {}{ans} (will be restored)", tq.code, tq.question),
                Style::default().fg(Color::Green),
            )));
        }
    }

    // Worktree discussion thread diff
    let cur_msgs = record.summary.thread.len();
    let tgt_msgs = target.summary.thread.len();
    if cur_msgs != tgt_msgs {
        changes += 1;
        lines.push(Line::from(Span::styled(
            format!("~ Discussion thread: {cur_msgs} → {tgt_msgs} message(s)"),
            Style::default().fg(Color::Yellow),
        )));
    }

    // Summary tickets diff
    if record.summary.tickets != target.summary.tickets {
        changes += 1;
        lines.push(Line::from(Span::styled(
            format!(
                "~ Summary tickets: {} → {}",
                record.summary.tickets.as_ref().map_or(0, Vec::len),
                target.summary.tickets.as_ref().map_or(0, Vec::len)
            ),
            Style::default().fg(Color::Yellow),
        )));
    }

    if changes == 0 {
        lines.push(Line::from(Span::styled(
            "No state differences — current workspace already matches this checkpoint.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    lines
}
