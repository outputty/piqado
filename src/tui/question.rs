use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::board::{MessageFrom, Question, QuestionBoard, QuestionStatus};
use crate::tui::app::App;
use crate::tui::markdown::{highlight_code, render_markdown};

pub fn render_question_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
    code: &str,
) {
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.round_headers.clear();
    app.layout.choice_buttons.clear();
    app.layout.composer_area = None;

    let Ok(q) = board.get(code) else {
        frame.render_widget(Paragraph::new(format!("Question {code} not found")), area);
        return;
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Breadcrumbs
            Constraint::Min(4),    // Body (description, example, options, rounds)
            Constraint::Length(3), // Composer
        ])
        .split(area);

    // 1. Breadcrumbs
    let crumbs = build_breadcrumbs(board, q);
    let status_badge = match q.status {
        QuestionStatus::Open if q.blocking => " [BLOCKING]",
        QuestionStatus::Open => " [open]",
        QuestionStatus::Final => " [answered]",
        QuestionStatus::Dropped => " [dropped]",
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(crumbs, Style::default().fg(Color::Cyan)),
            Span::styled(status_badge, Style::default().fg(Color::Yellow)),
        ])),
        chunks[0],
    );

    // 2. Body
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(Span::styled(
        format!("{}: {}", q.code, q.question),
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    if let Some(ref desc) = q.description {
        lines.extend(render_markdown(desc, app.show_raw_mermaid));
        lines.push(Line::from(""));
    }

    if let Some(ref ex) = q.example {
        lines.push(Line::from(Span::styled(
            "Example:",
            Style::default()
                .fg(Color::Gray)
                .add_modifier(Modifier::BOLD),
        )));
        lines.extend(highlight_code(ex, Some("ts")));
        lines.push(Line::from(""));
    }

    // Options
    let body_y = chunks[1].y;
    for (idx, opt) in q.options.iter().enumerate() {
        let letter = char::from(b'A' + (idx as u8));
        let selected = app.selected_for(&q.code).contains(&idx);
        let excluded = app.excluded_by(q, idx);
        let marker = if q.multiple {
            if selected {
                "[x]"
            } else {
                "[ ]"
            }
        } else if selected {
            "(•)"
        } else {
            "( )"
        };
        let excl_note = excluded
            .map(|c| format!(" (excluded by {c})"))
            .unwrap_or_default();
        let line_y = body_y + lines.len() as u16;
        if line_y < chunks[1].y + chunks[1].height {
            app.layout
                .option_rows
                .push((Rect::new(chunks[1].x, line_y, chunks[1].width, 1), idx));
        }
        let style = if excluded.is_some() {
            Style::default().fg(Color::DarkGray)
        } else if selected {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        lines.push(Line::from(Span::styled(
            format!("  {marker} {letter}. {}{excl_note}", opt.label),
            style,
        )));
        if let Some(ref detail) = opt.detail {
            lines.push(Line::from(Span::styled(
                format!("      {detail}"),
                Style::default().fg(Color::Gray),
            )));
        }
        if let Some(ref ctx) = opt.context {
            for cline in render_markdown(ctx, app.show_raw_mermaid) {
                lines.push(cline);
            }
        }
    }

    // Action bar: [Answer] / [Undo]
    lines.push(Line::from(""));
    let btn_y = body_y + lines.len() as u16;
    if btn_y < chunks[1].y + chunks[1].height {
        app.layout.answer_button = Some(Rect::new(chunks[1].x, btn_y, 8, 1));
        app.layout.undo_button = Some(Rect::new(chunks[1].x + 10, btn_y, 6, 1));
    }
    let ans_label = match q.answer {
        Some(ref a) => format!("[Answer]  [Undo]   Current: {a}"),
        None => "[Answer]  [Undo]".to_string(),
    };
    lines.push(Line::from(Span::styled(
        ans_label,
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    )));

    // Discussion rounds
    if let Ok(rounds) = board.rounds_of(code) {
        if !rounds.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Discussion:",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            for round in rounds {
                let r_key = format!("q:{code}:r{}", round.number);
                let folded = app.folded_rounds.contains(&r_key);
                let header_y = body_y + lines.len() as u16;
                if header_y < chunks[1].y + chunks[1].height {
                    app.layout.round_headers.push((
                        Rect::new(chunks[1].x, header_y, chunks[1].width, 1),
                        r_key,
                    ));
                }
                let fold_icon = if folded { "▸" } else { "▾" };
                let summary_txt = round
                    .messages
                    .first()
                    .and_then(|m| m.summary.as_deref())
                    .unwrap_or("");
                lines.push(Line::from(Span::styled(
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
                        lines.push(Line::from(format!("  {who}: {}", msg.text)));
                        if let Some(ref choices) = msg.choices {
                            let c_y = body_y + lines.len() as u16;
                            let mut cx = chunks[1].x + 4;
                            let mut spans = vec![Span::raw("    ")];
                            for choice in choices {
                                let pill = format!("[{choice}]");
                                let pw = pill.chars().count() as u16;
                                if c_y < chunks[1].y + chunks[1].height {
                                    app.layout.choice_buttons.push((
                                        Rect::new(cx, c_y, pw, 1),
                                        m_idx,
                                        choice.clone(),
                                    ));
                                }
                                cx = cx.saturating_add(pw + 1);
                                let picked = msg
                                    .picked
                                    .as_ref()
                                    .is_some_and(|p| p.contains(choice));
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
                            lines.push(Line::from(spans));
                        }
                    }
                }
            }
        }
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.scroll_offset, 0)),
        chunks[1],
    );

    // 3. Composer
    app.layout.composer_area = Some(chunks[2]);
    let title = if app.composer_focused {
        " Composer (typing - Enter send, Esc blur) "
    } else {
        " Composer (press i to type, a/Enter answer, u undo, m mermaid) "
    };
    let composer_block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(if app.composer_focused {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::DarkGray)
        });
    frame.render_widget(
        Paragraph::new(app.current_draft()).block(composer_block),
        chunks[2],
    );
}

fn build_breadcrumbs(board: &QuestionBoard, q: &Question) -> String {
    let mut chain = vec![q.code.clone()];
    let mut cur = q.parent.clone();
    while let Some(p) = cur {
        chain.push(p.clone());
        cur = board.get(&p).ok().and_then(|pq| pq.parent.clone());
    }
    chain.reverse();
    let sec = q.section.as_deref().unwrap_or("General");
    format!("{sec} > {}", chain.join(" > "))
}
