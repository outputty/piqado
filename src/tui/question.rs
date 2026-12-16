use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::board::{Question, QuestionBoard, QuestionStatus};
use crate::tui::app::{ActivePage, App, ComposeTarget, Focus, InputMode, ResizeHandle};
use crate::tui::markdown::render_markdown_with_width;
use crate::tui::{
    centered_rect, push_blank_if_needed, push_code_section, push_markdown_section, render_composer,
    render_scrollable_body, render_scrollable_lines, wrapped_line_rows,
};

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

    // Pre-build compact 1-line Answers overview (press `e` for full expanded answers modal).
    let selected_indices = app.effective_selected(q);
    let mut answer_lines: Vec<Line<'static>> = Vec::new();
    let mut option_line_offsets: Vec<(usize, usize)> = Vec::new();
    let any_details = q
        .options
        .iter()
        .any(|o| o.detail.is_some() || o.context.is_some());
    for (idx, opt) in q.options.iter().enumerate() {
        let letter = char::from(b'A' + (idx as u8));
        let selected = selected_indices.contains(&idx);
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
            && !app.answers_modal_open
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
        answer_lines.push(Line::from(Span::styled(
            format!("{cursor} {marker} {letter}. {}{excl_note}", opt.label),
            style,
        )));
    }

    if let Some(ref ans) = q.answer {
        if selected_indices.is_empty() {
            push_markdown_section(
                &mut answer_lines,
                "Your answer",
                Color::Green,
                ans,
                app.show_raw_mermaid,
                None,
            );
        }
    }
    if let Some(ref notes) = q.notes {
        push_markdown_section(
            &mut answer_lines,
            "Notes",
            Color::Gray,
            notes,
            app.show_raw_mermaid,
            None,
        );
    }

    // Panel layout inside main content column: Question on top, Answers (+ freeform field) below.
    app.layout.question_page_area = area;
    let (question_area, answers_area) = if app.zoomed {
        match app.focus {
            Focus::Question => (Some(area), None),
            Focus::Answers => (None, Some(area)),
            _ => (Some(area), None),
        }
    } else {
        let min_ans_h = (input_h + 5).max(7);
        let max_custom_h = area.height.saturating_sub(5).max(min_ans_h);
        let answers_h = if let Some(custom_h) = app.answers_height {
            custom_h.clamp(min_ans_h, max_custom_h)
        } else {
            let desired_ans_h = (answer_lines.len() as u16) + input_h + 4;
            let max_ans_h = area
                .height
                .saturating_mul(55)
                .saturating_div(100)
                .max(min_ans_h);
            desired_ans_h.min(max_ans_h).max(min_ans_h)
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(answers_h)])
            .split(area);
        app.layout.resize_handles.push((
            Rect::new(
                rows[0].x,
                rows[0].y + rows[0].height.saturating_sub(1),
                rows[0].width,
                2,
            ),
            ResizeHandle::QuestionVsAnswers,
        ));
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
            push_blank_if_needed(&mut q_lines);
            q_lines.extend(render_markdown_with_width(
                desc,
                app.show_raw_mermaid,
                md_width,
            ));
            push_blank_if_needed(&mut q_lines);
        }

        if let Some(ref ex) = q.example {
            if ex.trim_start().starts_with("```") {
                push_markdown_section(
                    &mut q_lines,
                    "Example",
                    Color::White,
                    ex,
                    app.show_raw_mermaid,
                    md_width,
                );
            } else {
                push_code_section(&mut q_lines, "Example", Color::White, ex, Some("ts"));
            }
        }

        render_scrollable_body(frame, q_inner, app, q_lines);
    }

    // 2. Answers container with options + always-present freeform answer input field
    if let Some(a_area) = answers_area {
        let expand_hint = if any_details { " [e: expand]" } else { "" };
        let answers_title = match (q.multiple, app.zoomed && app.focus == Focus::Answers) {
            (true, true) => format!(" Answers (multi-select){expand_hint} [zoomed - z/Esc] "),
            (true, false) => format!(" Answers (multi-select){expand_hint} "),
            (false, true) => format!(" Answers{expand_hint} [zoomed - z/Esc] "),
            (false, false) => format!(" Answers{expand_hint} "),
        };
        let answers_border = if app.focus == Focus::Answers
            && !app.is_composing()
            && !app.discussion_open
            && !app.answers_modal_open
        {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let answers_block = Block::default()
            .title(answers_title)
            .borders(Borders::ALL)
            .padding(Padding::new(1, 1, 1, 0))
            .border_style(Style::default().fg(answers_border));
        let ans_inner = answers_block.inner(a_area);
        frame.render_widget(answers_block, a_area);

        let (opts_area, freeform_area) = if ans_inner.height > input_h + 2 {
            let a_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(1),
                    Constraint::Length(1),
                    Constraint::Length(input_h),
                ])
                .split(ans_inner);
            (a_chunks[0], a_chunks[2])
        } else {
            let capped_input_h = input_h.min(ans_inner.height.saturating_sub(1));
            let a_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(1), Constraint::Length(capped_input_h)])
                .split(ans_inner);
            (a_chunks[0], a_chunks[1])
        };
        app.layout.answer_composer_area = Some(freeform_area);

        if app.answers_follow_focus && opts_area.height > 0 {
            if let Some(&(target_row, _)) = option_line_offsets
                .iter()
                .find(|&&(_, idx)| idx == app.focused_option)
            {
                let target = target_row as u16;
                if target < app.answers_scroll {
                    app.answers_scroll = target;
                } else if target >= app.answers_scroll.saturating_add(opts_area.height) {
                    app.answers_scroll = target.saturating_sub(opts_area.height.saturating_sub(1));
                }
            }
            app.answers_follow_focus = false;
        }

        render_scrollable_lines(
            frame,
            opts_area,
            &mut app.answers_scroll,
            &mut app.answers_scroll_max,
            answer_lines,
        );

        for (offset, opt_idx) in option_line_offsets {
            let rel = (offset as isize) - (app.answers_scroll as isize);
            if rel >= 0 && (rel as u16) < opts_area.height {
                let y = opts_area.y + rel as u16;
                app.layout
                    .option_rows
                    .push((Rect::new(opts_area.x, y, opts_area.width, 1), opt_idx));
            }
        }

        let composing_answer = !app.discussion_open
            && !app.answers_modal_open
            && matches!(app.mode, InputMode::Compose(ComposeTarget::Answer));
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

/// Renders the floating Expanded Answers modal (opened on `e`, closed on `Esc`/`e`).
/// Unwraps every answer option with the answer as a bold heading and its detail/context
/// rendered as paragraphs below, while allowing direct selection or freeform input.
pub fn render_answers_modal(
    frame: &mut Frame,
    full: Rect,
    app: &mut App,
    board: &QuestionBoard,
    code: &str,
) {
    app.layout.answers_modal_area = None;
    app.layout.answers_modal_option_rows.clear();
    app.layout.answers_modal_composer_area = None;

    let Ok(q) = board.get(code) else {
        return;
    };

    let win = centered_rect(82, 82, full);
    app.layout.answers_modal_area = Some(win);
    frame.render_widget(Clear, win);

    let mode_tag = if q.multiple { " (multi-select)" } else { "" };
    let title = format!(
        " Answers — {}{mode_tag}  [Space/Enter select • n freeform • Esc close] ",
        q.code
    );
    let block = Block::default()
        .title(Line::from(Span::styled(
            title,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .padding(Padding::new(1, 1, 1, 0))
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(win);
    frame.render_widget(block, win);

    let ans_key = app.answer_draft_key();
    let input_h = app.composer_height_for(&ans_key);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(input_h)])
        .split(inner);

    let opts_area = chunks[0];
    let freeform_area = chunks[1];
    app.layout.answers_modal_composer_area = Some(freeform_area);

    let line_w = opts_area.width.max(1) as usize;
    let md_width = Some(opts_area.width.saturating_sub(1).max(1) as usize);
    let selected_indices = app.effective_selected(q);
    let composing_answer = matches!(app.mode, InputMode::Compose(ComposeTarget::Answer));

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut heading_visual_rows: Vec<(usize, usize)> = Vec::new();
    let mut visual_row: usize = 0;

    let push_line =
        |lines: &mut Vec<Line<'static>>, visual_row: &mut usize, mut line: Line<'static>| {
            line.style = line.style.remove_modifier(Modifier::UNDERLINED);
            for span in &mut line.spans {
                span.style = span.style.remove_modifier(Modifier::UNDERLINED);
            }
            *visual_row += wrapped_line_rows(&line, line_w);
            lines.push(line);
        };

    for (idx, opt) in q.options.iter().enumerate() {
        let letter = char::from(b'A' + (idx as u8));
        let selected = selected_indices.contains(&idx);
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
        let is_focused = !composing_answer && app.focused_option == idx;
        let cursor = if is_focused { "▸" } else { " " };

        let heading_style = if excluded.is_some() {
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD)
        } else if is_focused {
            Style::default()
                .fg(if selected { Color::Green } else { Color::Cyan })
                .add_modifier(Modifier::BOLD)
        } else if selected {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        };

        heading_visual_rows.push((visual_row, idx));
        push_line(
            &mut lines,
            &mut visual_row,
            Line::from(Span::styled(
                format!("{cursor} {marker} {letter}. {}{excl_note}", opt.label),
                heading_style,
            )),
        );

        let has_both = opt.detail.is_some() && opt.context.is_some();
        if let Some(ref detail) = opt.detail {
            push_line(&mut lines, &mut visual_row, Line::from(""));
            if has_both {
                push_line(
                    &mut lines,
                    &mut visual_row,
                    Line::from(Span::styled(
                        "Details",
                        Style::default()
                            .fg(Color::Gray)
                            .add_modifier(Modifier::BOLD),
                    )),
                );
            }
            for dline in render_markdown_with_width(detail, app.show_raw_mermaid, md_width) {
                push_line(&mut lines, &mut visual_row, dline);
            }
        }
        if let Some(ref ctx) = opt.context {
            push_line(&mut lines, &mut visual_row, Line::from(""));
            if has_both {
                push_line(
                    &mut lines,
                    &mut visual_row,
                    Line::from(Span::styled(
                        "Context",
                        Style::default()
                            .fg(Color::Gray)
                            .add_modifier(Modifier::BOLD),
                    )),
                );
            }
            for cline in render_markdown_with_width(ctx, app.show_raw_mermaid, md_width) {
                push_line(&mut lines, &mut visual_row, cline);
            }
        }

        // Blank paragraph separator between answer sections
        push_line(&mut lines, &mut visual_row, Line::from(""));
    }

    if let Some(ref ans) = q.answer {
        if selected_indices.is_empty() {
            push_line(
                &mut lines,
                &mut visual_row,
                Line::from(Span::styled(
                    "Your answer",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )),
            );
            for aline in render_markdown_with_width(ans, app.show_raw_mermaid, md_width) {
                push_line(&mut lines, &mut visual_row, aline);
            }
            push_line(&mut lines, &mut visual_row, Line::from(""));
        }
    }
    if let Some(ref notes) = q.notes {
        push_line(
            &mut lines,
            &mut visual_row,
            Line::from(Span::styled(
                "Notes",
                Style::default()
                    .fg(Color::Gray)
                    .add_modifier(Modifier::BOLD),
            )),
        );
        for nline in render_markdown_with_width(notes, app.show_raw_mermaid, md_width) {
            push_line(&mut lines, &mut visual_row, nline);
        }
    }

    // Auto-scroll to keep the focused option heading in view when moving with ↑/↓/j/k.
    if app.answers_modal_follow_focus {
        if let Some(&(target_row, _)) = heading_visual_rows
            .iter()
            .find(|&&(_, idx)| idx == app.focused_option)
        {
            let target = target_row as u16;
            let view_h = opts_area.height;
            if target < app.answers_modal_scroll {
                app.answers_modal_scroll = target;
            } else if target >= app.answers_modal_scroll.saturating_add(view_h) {
                app.answers_modal_scroll = target.saturating_sub(view_h.saturating_sub(1));
            }
        }
        app.answers_modal_follow_focus = false;
    }

    render_scrollable_lines(
        frame,
        opts_area,
        &mut app.answers_modal_scroll,
        &mut app.answers_modal_scroll_max,
        lines,
    );

    let scroll = app.answers_modal_scroll as usize;
    for (vrow, opt_idx) in heading_visual_rows {
        if vrow >= scroll {
            let rel_y = (vrow - scroll) as u16;
            if rel_y < opts_area.height {
                app.layout.answers_modal_option_rows.push((
                    Rect::new(opts_area.x, opts_area.y + rel_y, opts_area.width, 1),
                    opt_idx,
                ));
            }
        }
    }

    render_composer(
        frame,
        freeform_area,
        app,
        &ans_key,
        "Freeform answer / notes (n to type • Enter submit • Shift+Enter newline)",
        composing_answer,
    );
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
