use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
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
    app.sync_discussion_choice_selection();
    let active_choices = app.active_discussion_choices();
    let active_choice_msg_idx = active_choices.as_ref().map(|(idx, _)| *idx);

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
    let max_choice_width = inner.width.saturating_sub(4).max(20);
    let mut thread_idx: usize = 0;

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
            for msg in &round.messages {
                let current_thread_idx = thread_idx;
                thread_idx += 1;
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
                    if active_choice_msg_idx != Some(current_thread_idx) {
                        let mut spans = vec![Span::raw("    ")];
                        let mut rel_x: u16 = 4;
                        let mut row_offset = disc_lines.len();
                        for choice in choices {
                            let picked = msg.picked.as_ref().is_some_and(|p| p.contains(choice));
                            let pill = if picked {
                                format!("[✓ {choice}]")
                            } else {
                                format!("[{choice}]")
                            };
                            let pw = pill.chars().count() as u16;
                            if rel_x > 4 && rel_x.saturating_add(pw) > max_choice_width {
                                disc_lines.push(Line::from(spans));
                                spans = vec![Span::raw("    ")];
                                rel_x = 4;
                                row_offset = disc_lines.len();
                            }
                            choice_offsets.push((
                                row_offset,
                                current_thread_idx,
                                choice.clone(),
                                rel_x,
                                pw,
                            ));
                            rel_x = rel_x.saturating_add(pw + 1);
                            spans.push(Span::styled(
                                pill,
                                if picked {
                                    Style::default()
                                        .fg(Color::Green)
                                        .add_modifier(Modifier::BOLD)
                                } else {
                                    Style::default().fg(Color::Cyan)
                                },
                            ));
                            spans.push(Span::raw(" "));
                        }
                        if spans.len() > 1 {
                            disc_lines.push(Line::from(spans));
                        }
                    }
                }
            }
        } else {
            thread_idx += round.messages.len();
        }
    }

    if board
        .summary_snapshot()
        .thread
        .last()
        .is_some_and(|m| m.from == MessageFrom::User)
    {
        let dots = match app.anim_tick % 3 {
            0 => ".",
            1 => "..",
            _ => "...",
        };
        disc_lines.push(Line::from(Span::styled(
            format!("  agent: Replying{dots}"),
            Style::default()
                .fg(Color::Yellow)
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
    let (thread_area, popup_area, composer_area) = if let Some((_, ref choices)) = active_choices {
        let popup_h = (choices.len().min(8) as u16).saturating_add(2);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(3),
                Constraint::Length(popup_h),
                Constraint::Length(input_h),
            ])
            .split(inner);
        (chunks[0], Some(chunks[1]), chunks[2])
    } else {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(input_h)])
            .split(inner);
        (chunks[0], None, chunks[1])
    };

    render_scrollable_lines(
        frame,
        thread_area,
        &mut app.discussion_scroll,
        &mut app.discussion_scroll_max,
        disc_lines,
    );

    let scroll = app.discussion_scroll as usize;
    for (line_idx, r_key) in round_offsets {
        if line_idx >= scroll {
            let rel_y = (line_idx - scroll) as u16;
            if rel_y < thread_area.height {
                app.layout.round_headers.push((
                    Rect::new(thread_area.x, thread_area.y + rel_y, thread_area.width, 1),
                    r_key,
                ));
            }
        }
    }
    for (line_idx, m_idx, choice, rel_x, pw) in choice_offsets {
        if line_idx >= scroll {
            let rel_y = (line_idx - scroll) as u16;
            if rel_y < thread_area.height {
                app.layout.choice_buttons.push((
                    Rect::new(thread_area.x + rel_x, thread_area.y + rel_y, pw, 1),
                    m_idx,
                    choice,
                ));
            }
        }
    }

    if let (Some(area), Some((msg_idx, choices))) = (popup_area, active_choices) {
        let popup_block = Block::default()
            .title(Line::from(Span::styled(
                " Choose an answer (↑↓ select • Enter send • 1-9 quick pick) ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan));
        let popup_inner = popup_block.inner(area);
        frame.render_widget(popup_block, area);

        let active_idx = app
            .discussion_choice_idx
            .min(choices.len().saturating_sub(1));
        let mut opt_lines = Vec::with_capacity(choices.len());
        for (i, choice) in choices.iter().enumerate() {
            let selected = i == active_idx;
            let prefix = if selected { "▸ " } else { "  " };
            let label = format!("{prefix}{}. {choice}", i + 1);
            let style = if selected {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };
            opt_lines.push(Line::from(Span::styled(label, style)));
            if (i as u16) < popup_inner.height {
                app.layout.choice_buttons.push((
                    Rect::new(
                        popup_inner.x,
                        popup_inner.y + i as u16,
                        popup_inner.width,
                        1,
                    ),
                    msg_idx,
                    choice.clone(),
                ));
            }
        }
        frame.render_widget(Paragraph::new(opt_lines), popup_inner);
    }

    let composer_title = if popup_area.is_some() {
        "Or type a custom reply / drop image (Enter send • Shift+Enter newline)"
    } else {
        "Message / drop image (Enter send • Shift+Enter newline)"
    };
    render_composer(frame, composer_area, app, &key, composer_title, true);
}
