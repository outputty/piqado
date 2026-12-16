use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard};
use crate::tui::app::App;
use crate::tui::{centered_rect, render_composer, render_scrollable_lines};

/// Renders the distinct floating worktree-level Discussion window (opened on `i`, closed on `Esc`)
/// that drives the active worktree with messages and drag-and-drop image attachments.
pub fn render_discussion_window(
    frame: &mut Frame,
    full: Rect,
    app: &mut App,
    board: &QuestionBoard,
) {
    app.layout.round_headers.clear();
    app.layout.choice_buttons.clear();
    app.layout.discussion_window_area = None;

    let win = centered_rect(82, 80, full);
    app.layout.discussion_window_area = Some(win);

    frame.render_widget(Clear, win);

    let (context_label, ws_key) = app
        .current_board()
        .map(|b| {
            let (proj, ws) = b.project_and_workspace();
            (format!("{proj}/{ws}"), b.workspace_key.clone())
        })
        .unwrap_or_else(|| ("Worktree".to_string(), "ws".to_string()));
    let rounds = board.summary_rounds();
    let placeholder = "No messages yet. Type below or drop an image to steer this worktree.";

    let title = format!(" Discussion — {context_label}  [Esc close] ");
    let block = Block::default()
        .title(Line::from(Span::styled(
            title,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .padding(Padding::new(1, 1, 0, 0))
        .border_style(Style::default().fg(Color::Yellow));
    let inner = block.inner(win);
    frame.render_widget(block, win);

    let mut disc_lines: Vec<Line<'static>> = Vec::new();
    let mut round_offsets: Vec<(usize, String)> = Vec::new();
    let mut choice_offsets: Vec<(usize, usize, String, u16, u16)> = Vec::new();
    let prefix_key = format!("ws:{ws_key}");

    for round in &rounds {
        let r_key = format!("{prefix_key}:r{}", round.number);
        let folded = app.folded_rounds.contains(&r_key);
        round_offsets.push((disc_lines.len(), r_key));
        let fold_icon = if folded { "▸" } else { "▾" };
        let summary_txt = round
            .messages
            .first()
            .and_then(|m| m.summary.as_deref())
            .unwrap_or("");
        disc_lines.push(Line::from(Span::styled(
            format!("{fold_icon} Round {} {summary_txt}", round.number),
            Style::default().fg(Color::Yellow),
        )));

        if !folded {
            for (m_idx, msg) in round.messages.iter().enumerate() {
                let who = match msg.from {
                    MessageFrom::User => "you",
                    MessageFrom::Agent => "agent",
                    MessageFrom::Session => "session",
                };
                let img_tag = if msg.images.is_empty() {
                    String::new()
                } else {
                    let names: Vec<String> = msg
                        .images
                        .iter()
                        .map(|i| format!("[img: {}]", i.filename()))
                        .collect();
                    format!(" {}", names.join(" "))
                };
                let mut msg_lines = msg.text.lines();
                let first_line = msg_lines.next().unwrap_or("");
                disc_lines.push(Line::from(format!("  {who}: {first_line}{img_tag}")));
                for cont in msg_lines {
                    disc_lines.push(Line::from(format!("    {cont}")));
                }
                if let Some(ref choices) = msg.choices {
                    let row_offset = disc_lines.len();
                    let mut rel_x: u16 = 4;
                    let mut spans = vec![Span::raw("    ")];
                    for choice in choices {
                        let pill = format!("[{choice}]");
                        let pw = pill.chars().count() as u16;
                        choice_offsets.push((row_offset, m_idx, choice.clone(), rel_x, pw));
                        rel_x = rel_x.saturating_add(pw + 1);
                        let picked = msg.picked.as_ref().is_some_and(|p| p.contains(choice));
                        spans.push(Span::styled(
                            pill,
                            if picked {
                                Style::default().fg(Color::Green)
                            } else {
                                Style::default().fg(Color::Cyan)
                            },
                        ));
                        spans.push(Span::raw(" "));
                    }
                    disc_lines.push(Line::from(spans));
                }
            }
        }
    }

    if board
        .summary_snapshot()
        .thread
        .last()
        .is_some_and(|m| m.from == MessageFrom::User)
    {
        disc_lines.push(Line::from(Span::styled(
            "  agent: thinking…",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
        )));
    }

    if disc_lines.is_empty() {
        disc_lines.push(Line::from(Span::styled(
            placeholder,
            Style::default().fg(Color::DarkGray),
        )));
    }

    let key = app.discussion_draft_key();
    let input_h = app.composer_height_for(&key);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(input_h)])
        .split(inner);

    render_scrollable_lines(
        frame,
        chunks[0],
        &mut app.discussion_scroll,
        &mut app.discussion_scroll_max,
        disc_lines,
    );

    let scroll = app.discussion_scroll as usize;
    for (line_idx, r_key) in round_offsets {
        if line_idx >= scroll {
            let rel_y = (line_idx - scroll) as u16;
            if rel_y < chunks[0].height {
                app.layout.round_headers.push((
                    Rect::new(chunks[0].x, chunks[0].y + rel_y, chunks[0].width, 1),
                    r_key,
                ));
            }
        }
    }
    for (line_idx, m_idx, choice, rel_x, pw) in choice_offsets {
        if line_idx >= scroll {
            let rel_y = (line_idx - scroll) as u16;
            if rel_y < chunks[0].height {
                app.layout.choice_buttons.push((
                    Rect::new(chunks[0].x + rel_x, chunks[0].y + rel_y, pw, 1),
                    m_idx,
                    choice,
                ));
            }
        }
    }

    render_composer(
        frame,
        chunks[1],
        app,
        &key,
        "Message / drop image (Enter send • Shift+Enter newline)",
        true,
    );
}
