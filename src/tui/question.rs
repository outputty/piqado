use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

use crate::board::{Question, QuestionBoard, QuestionStatus};
use crate::tui::app::{ActivePage, App, ComposeTarget, Focus, InputMode};
use crate::tui::markdown::{highlight_code, render_markdown_with_width};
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
    app.layout.breadcrumb_links.clear();
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.answer_composer_area = None;

    let Ok(q) = board.get(code) else {
        frame.render_widget(Paragraph::new(format!("Question {code} not found")), area);
        return;
    };

    let ans_key = app.answer_draft_key();
    let input_h = app.composer_height_for(&ans_key);

    // Pre-build Answers lines so we can size the Answers container accurately.
    let inner_w = area.width.saturating_sub(6) as usize;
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

        let is_focused = app.focus == Focus::Answers
            && !app.is_composing()
            && !app.discussion_open
            && app.focused_option == idx;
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
                for cline in render_markdown_with_width(ctx, app.show_raw_mermaid, Some(inner_w)) {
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

    // Panel layout inside main content column: Question on top, Answers (+ freeform field) below.
    let (question_area, answers_area) = if app.zoomed {
        match app.focus {
            Focus::Question => (Some(area), None),
            Focus::Answers => (None, Some(area)),
            _ => (Some(area), None),
        }
    } else {
        let desired_ans_h = (answer_lines.len() as u16) + input_h + 2;
        let max_ans_h = area.height.saturating_mul(55).saturating_div(100).max(8);
        let answers_h = desired_ans_h.min(max_ans_h).max(input_h + 3);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(answers_h)])
            .split(area);
        (Some(rows[0]), Some(rows[1]))
    };

    app.layout.question_area = question_area;
    app.layout.answers_area = answers_area;

    // 1. Question container with clickable breadcrumbs in the container label
    if let Some(q_area) = question_area {
        let (crumb_line, crumb_links) = build_clickable_breadcrumbs(
            board,
            q,
            q_area,
            app.zoomed && app.focus == Focus::Question,
        );
        app.layout.breadcrumb_links = crumb_links;

        let q_border =
            if app.focus == Focus::Question && !app.is_composing() && !app.discussion_open {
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

        let md_width = Some(q_inner.width.saturating_sub(1) as usize);
        let mut q_lines: Vec<Line<'static>> = Vec::new();
        q_lines.push(Line::from(Span::styled(
            format!("{}: {}", q.code, q.question),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )));
        q_lines.push(Line::from(""));

        if let Some(ref desc) = q.description {
            q_lines.extend(render_markdown_with_width(
                desc,
                app.show_raw_mermaid,
                md_width,
            ));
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

    // 2. Answers container with options + always-present freeform answer input field
    if let Some(a_area) = answers_area {
        let answers_title = match (q.multiple, app.zoomed && app.focus == Focus::Answers) {
            (true, true) => " Answers (multi-select) [zoomed - z/Esc] ",
            (true, false) => " Answers (multi-select) ",
            (false, true) => " Answers [zoomed - z/Esc] ",
            (false, false) => " Answers ",
        };
        let answers_border =
            if app.focus == Focus::Answers && !app.is_composing() && !app.discussion_open {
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

        let a_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(input_h)])
            .split(ans_inner);

        let opts_area = a_chunks[0];
        let freeform_area = a_chunks[1];
        app.layout.answer_composer_area = Some(freeform_area);

        for (offset, opt_idx) in option_line_offsets {
            let rel = (offset as isize) - (app.answers_scroll as isize);
            if rel >= 0 && (rel as u16) < opts_area.height {
                let y = opts_area.y + rel as u16;
                app.layout
                    .option_rows
                    .push((Rect::new(opts_area.x, y, opts_area.width, 1), opt_idx));
            }
        }
        let btn_rel = (btn_line_offset as isize) - (app.answers_scroll as isize);
        if btn_rel >= 0 && (btn_rel as u16) < opts_area.height {
            let btn_y = opts_area.y + btn_rel as u16;
            app.layout.answer_button = Some(Rect::new(opts_area.x, btn_y, 8, 1));
            app.layout.undo_button = Some(Rect::new(opts_area.x + 10, btn_y, 6, 1));
        }

        render_scrollable_lines(
            frame,
            opts_area,
            &mut app.answers_scroll,
            &mut app.answers_scroll_max,
            answer_lines,
        );

        let composing_answer =
            !app.discussion_open && matches!(app.mode, InputMode::Compose(ComposeTarget::Answer));
        render_composer(
            frame,
            freeform_area,
            app,
            &ans_key,
            "Freeform answer / notes (n to type • Enter submit • Shift+Enter newline)",
            composing_answer,
        );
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
