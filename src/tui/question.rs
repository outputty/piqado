use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

use crate::board::{MessageFrom, Question, QuestionBoard, QuestionStatus};
use crate::tui::app::{ActivePage, App, Focus};
use crate::tui::markdown::{highlight_code, render_markdown};
use crate::tui::{render_composer, render_scrollable_body, render_scrollable_lines};

pub fn render_question_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
    code: &str,
) {
    app.layout.question_area = None;
    app.layout.answers_area = None;
    app.layout.discussion_area = None;
    app.layout.breadcrumb_links.clear();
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

    // Pre-build Answers lines so we can size the Answers container accurately.
    let mut answer_lines: Vec<Line<'static>> = Vec::new();
    let mut option_line_offsets: Vec<(usize, usize)> = Vec::new();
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
        option_line_offsets.push((answer_lines.len(), idx));

        let is_focused =
            app.focus == Focus::Answers && !app.is_composing() && app.focused_option == idx;
        let cursor = if is_focused { "▸" } else { " " };
        let style = if excluded.is_some() {
            Style::default().fg(Color::DarkGray)
        } else if is_focused {
            Style::default()
                .fg(if selected { Color::Green } else { Color::Cyan })
                .add_modifier(Modifier::BOLD)
        } else if selected {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        let has_details = opt.detail.is_some() || opt.context.is_some();
        let expanded = app.is_option_expanded(&q.code, idx);
        let detail_hint = if has_details {
            if expanded {
                "  ▾"
            } else {
                "  ▸ details (e)"
            }
        } else {
            ""
        };
        answer_lines.push(Line::from(vec![
            Span::styled(
                format!("{cursor} {marker} {letter}. {}{excl_note}", opt.label),
                style,
            ),
            Span::styled(detail_hint, Style::default().fg(Color::DarkGray)),
        ]));
        if expanded {
            if let Some(ref detail) = opt.detail {
                answer_lines.push(Line::from(Span::styled(
                    format!("        {detail}"),
                    Style::default().fg(Color::Gray),
                )));
            }
            if let Some(ref ctx) = opt.context {
                for cline in render_markdown(ctx, app.show_raw_mermaid) {
                    answer_lines.push(cline);
                }
            }
        }
    }

    if !answer_lines.is_empty() {
        answer_lines.push(Line::from(""));
    }
    let btn_line_offset = answer_lines.len();
    let ans_label = match q.answer {
        Some(ref a) => format!("[Answer]  [Undo]   Current: {a}"),
        None => "[Answer]  [Undo]".to_string(),
    };
    answer_lines.push(Line::from(Span::styled(
        ans_label,
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    )));

    // Build Discussion lines (panel is always rendered with its own input field).
    let rounds = board.rounds_of(code).unwrap_or_default();
    let mut disc_lines: Vec<Line<'static>> = Vec::new();
    let mut round_offsets: Vec<(usize, String)> = Vec::new();
    let mut choice_offsets: Vec<(usize, usize, String, u16, u16)> = Vec::new();
    for round in &rounds {
        let r_key = format!("q:{code}:r{}", round.number);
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
                disc_lines.push(Line::from(format!("  {who}: {}{img_tag}", msg.text)));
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
    if disc_lines.is_empty() {
        disc_lines.push(Line::from(Span::styled(
            "No messages yet. Press i or drop an image below.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    // Panel layout: full-screen zoom vs wide (Discussion right) vs narrow (Discussion below Answers).
    let (question_area, answers_area, disc_area) = if app.zoomed {
        match app.focus {
            Focus::Question => (Some(area), None, None),
            Focus::Answers => (None, Some(area), None),
            Focus::Discussion => (None, None, Some(area)),
            Focus::Sidebar => (Some(area), None, None),
        }
    } else {
        let answers_h = ((answer_lines.len() as u16) + 2).min(area.height.saturating_div(2).max(5));
        if area.width >= 85 {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
                .split(area);
            let left = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(5), Constraint::Length(answers_h)])
                .split(cols[0]);
            (Some(left[0]), Some(left[1]), Some(cols[1]))
        } else {
            let disc_h = ((disc_lines.len() as u16) + 6).clamp(7, 12);
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(5),
                    Constraint::Length(answers_h),
                    Constraint::Length(disc_h),
                ])
                .split(area);
            (Some(rows[0]), Some(rows[1]), Some(rows[2]))
        }
    };

    app.layout.question_area = question_area;
    app.layout.answers_area = answers_area;
    app.layout.discussion_area = disc_area;

    // 1. Question container with clickable breadcrumbs in the container label
    if let Some(q_area) = question_area {
        let (crumb_line, crumb_links) = build_clickable_breadcrumbs(
            board,
            q,
            q_area,
            app.zoomed && app.focus == Focus::Question,
        );
        app.layout.breadcrumb_links = crumb_links;

        let q_border = if app.focus == Focus::Question && !app.is_composing() {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let q_block = Block::default()
            .title(crumb_line)
            .borders(Borders::ALL)
            .padding(Padding::new(2, 2, 1, 0))
            .border_style(Style::default().fg(q_border));
        let q_inner = q_block.inner(q_area);
        frame.render_widget(q_block, q_area);

        let mut q_lines: Vec<Line<'static>> = Vec::new();
        q_lines.push(Line::from(Span::styled(
            format!("{}: {}", q.code, q.question),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )));
        q_lines.push(Line::from(""));

        if let Some(ref desc) = q.description {
            q_lines.extend(render_markdown(desc, app.show_raw_mermaid));
            q_lines.push(Line::from(""));
        }

        if let Some(ref ex) = q.example {
            q_lines.push(Line::from(Span::styled(
                "Example:",
                Style::default()
                    .fg(Color::Gray)
                    .add_modifier(Modifier::BOLD),
            )));
            q_lines.extend(highlight_code(ex, Some("ts")));
        }

        render_scrollable_body(frame, q_inner, app, q_lines);
    }

    // 2. Answers container
    if let Some(a_area) = answers_area {
        let answers_title = match (q.multiple, app.zoomed && app.focus == Focus::Answers) {
            (true, true) => " Answers (multi-select) [zoomed - z/Esc] ",
            (true, false) => " Answers (multi-select) ",
            (false, true) => " Answers [zoomed - z/Esc] ",
            (false, false) => " Answers ",
        };
        let answers_border = if app.focus == Focus::Answers && !app.is_composing() {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let answers_block = Block::default()
            .title(answers_title)
            .borders(Borders::ALL)
            .padding(Padding::new(2, 2, 0, 0))
            .border_style(Style::default().fg(answers_border));
        let ans_inner = answers_block.inner(a_area);
        frame.render_widget(answers_block, a_area);

        for (offset, opt_idx) in option_line_offsets {
            let rel = (offset as isize) - (app.answers_scroll as isize);
            if rel >= 0 && (rel as u16) < ans_inner.height {
                let y = ans_inner.y + rel as u16;
                app.layout
                    .option_rows
                    .push((Rect::new(ans_inner.x, y, ans_inner.width, 1), opt_idx));
            }
        }
        let btn_rel = (btn_line_offset as isize) - (app.answers_scroll as isize);
        if btn_rel >= 0 && (btn_rel as u16) < ans_inner.height {
            let btn_y = ans_inner.y + btn_rel as u16;
            app.layout.answer_button = Some(Rect::new(ans_inner.x, btn_y, 8, 1));
            app.layout.undo_button = Some(Rect::new(ans_inner.x + 10, btn_y, 6, 1));
        }

        render_scrollable_lines(
            frame,
            ans_inner,
            &mut app.answers_scroll,
            &mut app.answers_scroll_max,
            answer_lines,
        );
    }

    // 3. Discussion container with embedded input field
    if let Some(d_area) = disc_area {
        let disc_title = if app.zoomed && app.focus == Focus::Discussion {
            " Discussion [zoomed - z/Esc] "
        } else {
            " Discussion "
        };
        let disc_border = if app.focus == Focus::Discussion {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let disc_block = Block::default()
            .title(disc_title)
            .borders(Borders::ALL)
            .padding(Padding::new(1, 1, 1, 0))
            .border_style(Style::default().fg(disc_border));
        let d_inner = disc_block.inner(d_area);
        frame.render_widget(disc_block, d_area);

        let input_h = app.composer_height();
        let d_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(input_h)])
            .split(d_inner);

        for (offset, r_key) in round_offsets {
            let y = d_chunks[0].y + offset as u16;
            if y < d_chunks[0].y + d_chunks[0].height {
                app.layout
                    .round_headers
                    .push((Rect::new(d_chunks[0].x, y, d_chunks[0].width, 1), r_key));
            }
        }
        for (row_offset, m_idx, choice, rel_x, pw) in choice_offsets {
            let y = d_chunks[0].y + row_offset as u16;
            if y < d_chunks[0].y + d_chunks[0].height {
                app.layout.choice_buttons.push((
                    Rect::new(d_chunks[0].x + rel_x, y, pw, 1),
                    m_idx,
                    choice,
                ));
            }
        }

        render_scrollable_lines(
            frame,
            d_chunks[0],
            &mut app.discussion_scroll,
            &mut app.discussion_scroll_max,
            disc_lines,
        );
        render_composer(frame, d_chunks[1], app, "Message or drop image");
    }
}

/// Builds the styled breadcrumb `Line` for the Question container border title and records
/// clickable `Rect`s for the section and ancestor/current question segments.
fn build_clickable_breadcrumbs(
    board: &QuestionBoard,
    q: &Question,
    container: Rect,
    zoomed: bool,
) -> (Line<'static>, Vec<(Rect, ActivePage)>) {
    let mut chain = vec![q.code.clone()];
    let mut cur = q.parent.clone();
    while let Some(p) = cur {
        chain.push(p.clone());
        cur = board.get(&p).ok().and_then(|pq| pq.parent.clone());
    }
    chain.reverse();

    let sec = q.section.as_deref().unwrap_or("General").to_string();
    let status_badge = match q.status {
        QuestionStatus::Open if q.blocking => " [BLOCKING]",
        QuestionStatus::Open => " [open]",
        QuestionStatus::Final => " [answered]",
        QuestionStatus::Dropped => " [dropped]",
    };

    let mut x = container.x.saturating_add(1);
    let y = container.y;
    let mut spans = vec![Span::raw(" ")];
    x = x.saturating_add(1);

    let mut links = Vec::new();

    let sec_w = sec.chars().count() as u16;
    links.push((Rect::new(x, y, sec_w, 1), ActivePage::Section(sec.clone())));
    spans.push(Span::styled(
        sec,
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::UNDERLINED),
    ));
    x = x.saturating_add(sec_w);

    for (idx, code) in chain.iter().enumerate() {
        spans.push(Span::styled(" > ", Style::default().fg(Color::DarkGray)));
        x = x.saturating_add(3);

        let w = code.chars().count() as u16;
        let is_last = idx + 1 == chain.len();
        links.push((Rect::new(x, y, w, 1), ActivePage::Question(code.clone())));
        let style = if is_last {
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::UNDERLINED)
        };
        spans.push(Span::styled(code.clone(), style));
        x = x.saturating_add(w);
    }

    spans.push(Span::styled(
        status_badge,
        Style::default().fg(Color::Yellow),
    ));
    if zoomed {
        spans.push(Span::styled(
            " [zoomed - z/Esc] ",
            Style::default().fg(Color::Cyan),
        ));
    } else {
        spans.push(Span::raw(" "));
    }

    (Line::from(spans), links)
}
