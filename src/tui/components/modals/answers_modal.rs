use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding};
use ratatui::Frame;

use crate::board::QuestionBoard;
use crate::tui::app::{App, ComposeTarget, InputMode};
use crate::tui::components::modals::ActiveModal;
use crate::tui::components::ui::{
    centered_rect, render_composer, render_scrollable, wrapped_line_rows, ScrollState,
};
use crate::tui::markdown::render_markdown_with_width;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnswersModalState {
    pub scroll: ScrollState,
    pub follow_focus: bool,
}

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

    let (mut scroll_state, mut follow_focus) = match &app.modal {
        ActiveModal::Answers(st) => (st.scroll, st.follow_focus),
        _ => (ScrollState::default(), false),
    };

    // Auto-scroll to keep the focused option heading in view when moving with ↑/↓/j/k.
    if follow_focus {
        if let Some(&(target_row, _)) = heading_visual_rows
            .iter()
            .find(|&&(_, idx)| idx == app.focused_option)
        {
            let target = target_row as u16;
            let view_h = opts_area.height;
            if target < scroll_state.offset {
                scroll_state.offset = target;
            } else if target >= scroll_state.offset.saturating_add(view_h) {
                scroll_state.offset = target.saturating_sub(view_h.saturating_sub(1));
            }
        }
        follow_focus = false;
    }

    render_scrollable(frame, opts_area, &mut scroll_state, lines);

    if let ActiveModal::Answers(st) = &mut app.modal {
        st.scroll = scroll_state;
        st.follow_focus = follow_focus;
    }

    let scroll = scroll_state.offset as usize;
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
