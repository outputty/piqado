use std::path::Path;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

use crate::board::QuestionStatus;
use crate::tui::app::{ActivePage, App, Focus, SidebarItem};

pub fn render_sidebar(frame: &mut Frame, area: Rect, app: &mut App) {
    app.layout.sidebar_area = area;
    app.layout.workspace_tabs.clear();
    app.layout.sidebar_items.clear();
    app.layout.hide_answered_rect = None;
    app.layout.archive_rect = None;

    let border_color = if app.focus == Focus::Sidebar {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let title = if app.zoomed && app.focus == Focus::Sidebar {
        " piqado [zoomed - z/Esc] "
    } else {
        " piqado "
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
            Constraint::Length(2), // Workspace switcher
            Constraint::Min(1),    // Tree items
            Constraint::Length(2), // Hide answered + Archive
        ])
        .split(inner);

    // 1. Workspace switcher
    let mut ws_spans = Vec::new();
    let mut x_cursor = chunks[0].x;
    for (idx, b) in app.boards.iter().enumerate() {
        let name = Path::new(&b.workspace_dir)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&b.workspace_key);
        let label = format!(" {name} ");
        let w = label.chars().count() as u16;
        let style = if idx == app.active_workspace_idx {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        if x_cursor + w <= chunks[0].x + chunks[0].width {
            app.layout
                .workspace_tabs
                .push((Rect::new(x_cursor, chunks[0].y, w, 1), idx));
        }
        x_cursor = x_cursor.saturating_add(w + 1);
        ws_spans.push(Span::styled(label, style));
        ws_spans.push(Span::raw(" "));
    }
    if ws_spans.is_empty() {
        ws_spans.push(Span::styled(
            "No workspaces",
            Style::default().fg(Color::DarkGray),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(ws_spans)), chunks[0]);

    // 2. Tree items: ★ Summary, Sections, indented Q1/Q1a/Q1aa
    let items = app.visible_sidebar_items();
    let board_opt = app.current_board().map(|r| r.to_board());
    let mut lines = Vec::new();
    for (row_idx, item) in items.iter().enumerate() {
        if row_idx as u16 >= chunks[1].height {
            break;
        }
        let rect = Rect::new(
            chunks[1].x,
            chunks[1].y + row_idx as u16,
            chunks[1].width,
            1,
        );
        app.layout.sidebar_items.push((rect, item.clone()));

        let is_active = match (item, &app.active_page) {
            (SidebarItem::Summary, ActivePage::Summary) => true,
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
    }
    frame.render_widget(Paragraph::new(lines), chunks[1]);

    // 3. Footer toggles: Hide answered + Archive
    let check = if app.hide_answered { "[x]" } else { "[ ]" };
    let hide_label = format!("{check} Hide answered");
    let hide_rect = Rect::new(
        chunks[2].x,
        chunks[2].y,
        (hide_label.chars().count() as u16).min(chunks[2].width),
        1,
    );
    app.layout.hide_answered_rect = Some(hide_rect);

    let archive_label = "[Archive]";
    let arch_rect = Rect::new(
        chunks[2].x,
        chunks[2].y + 1,
        (archive_label.chars().count() as u16).min(chunks[2].width),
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
        chunks[2],
    );
}
