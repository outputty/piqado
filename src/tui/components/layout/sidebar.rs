use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

use crate::board::{QuestionBoard, QuestionStatus};
use crate::tui::app::{ActivePage, App, Focus, SidebarItem};
use crate::tui::components::ui::render_scrollable;

pub fn render_sidebar(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board_opt: Option<&QuestionBoard>,
) {
    app.layout.sidebar_area = area;
    app.layout.sidebar_items.clear();
    app.layout.hide_answered_rect = None;
    app.layout.archive_rect = None;

    let border_color = if app.focus == Focus::Sidebar {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let title = if app.zoomed && app.focus == Focus::Sidebar {
        " Board [zoomed - z/Esc] "
    } else {
        " Board "
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .padding(Padding::new(1, 1, 1, 0))
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 3 || inner.width < 4 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(1),    // Tree items
            Constraint::Length(2), // Hide answered + Archive
        ])
        .split(inner);

    // 1. Distinct sections:
    //    - ★ Summary (page 1)
    //    - ☑ Todos (page 2)
    //    - ── ? Q&A (N open) ── (distinct Q&A section below)
    let items = app.visible_sidebar_items();
    let mut sidebar_scroll = app.sidebar_scroll();
    let mut lines = Vec::new();
    let open_qa_count = board_opt
        .as_ref()
        .map(|b| {
            b.tree()
                .iter()
                .filter(|r| r.question.status == QuestionStatus::Open)
                .count()
        })
        .unwrap_or(0);
    let mut qa_header_emitted = false;
    let mut visual_row = 0usize;

    for item in &items {
        if !qa_header_emitted
            && matches!(item, SidebarItem::Section(_) | SidebarItem::Question { .. })
        {
            qa_header_emitted = true;
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!("── ? Q&A ({open_qa_count} open) ──"),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )));
            visual_row += 2;
        }

        let visible_row = (visual_row as isize) - (sidebar_scroll.offset as isize);
        if visible_row >= 0 && (visible_row as u16) < chunks[0].height {
            let rect = Rect::new(
                chunks[0].x,
                chunks[0].y + visible_row as u16,
                chunks[0].width,
                1,
            );
            app.layout.sidebar_items.push((rect, item.clone()));
        }

        let is_active = match (item, &app.active_page) {
            (SidebarItem::Summary, ActivePage::Summary) => true,
            (SidebarItem::Todos, ActivePage::Todos) => true,
            (SidebarItem::Section(a), ActivePage::Section(b)) => a == b,
            (SidebarItem::Question { code: a, .. }, ActivePage::Question(b)) => a == b,
            _ => false,
        };
        let row_style = if is_active {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };

        let line = match item {
            SidebarItem::Summary => Line::from(Span::styled("★ Summary", row_style)),
            SidebarItem::Todos => {
                let done = app
                    .v2
                    .todos
                    .iter()
                    .filter(|t| t.status == crate::domain::TodoStatus::Completed)
                    .count();
                let total = app.v2.todos.len();
                Line::from(Span::styled(
                    format!("☑ Todos ({done}/{total})"),
                    if is_active {
                        row_style
                    } else {
                        Style::default().fg(Color::Green)
                    },
                ))
            }
            SidebarItem::Section(sec) => Line::from(Span::styled(
                format!("§ {sec}"),
                if is_active {
                    row_style
                } else {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                },
            )),
            SidebarItem::Question { code, depth } => {
                let indent = "  ".repeat(*depth + 1);
                let (badge, q_text) = board_opt
                    .as_ref()
                    .and_then(|b| b.get(code).ok())
                    .map(|q| {
                        let b = match q.status {
                            QuestionStatus::Open if q.blocking => "!",
                            QuestionStatus::Open => "●",
                            QuestionStatus::Final => "✓",
                            QuestionStatus::Dropped => "×",
                        };
                        (b, q.question.as_str())
                    })
                    .unwrap_or(("●", ""));
                Line::from(Span::styled(
                    format!("{indent}{badge} {code} {q_text}"),
                    row_style,
                ))
            }
        };
        lines.push(line);
        visual_row += 1;
    }

    if !qa_header_emitted {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "── ? Q&A (0 open) ──",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            "  No questions yet",
            Style::default().fg(Color::DarkGray),
        )));
    }
    render_scrollable(frame, chunks[0], &mut sidebar_scroll, lines);
    app.set_sidebar_scroll(sidebar_scroll);

    // 2. Footer toggles: Hide answered + Archive
    let check = if app.hide_answered { "[x]" } else { "[ ]" };
    let hide_label = format!("{check} Hide answered");
    let hide_rect = Rect::new(
        chunks[1].x,
        chunks[1].y,
        (hide_label.chars().count() as u16).min(chunks[1].width),
        1,
    );
    app.layout.hide_answered_rect = Some(hide_rect);

    let archive_label = "[Archive]";
    let arch_rect = Rect::new(
        chunks[1].x,
        chunks[1].y + 1,
        (archive_label.chars().count() as u16).min(chunks[1].width),
        1,
    );
    app.layout.archive_rect = Some(arch_rect);

    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(hide_label, Style::default().fg(Color::Gray))),
            Line::from(Span::styled(
                archive_label,
                Style::default().fg(Color::DarkGray),
            )),
        ]),
        chunks[1],
    );
}
