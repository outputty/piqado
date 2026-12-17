use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::tui::app::{ActivePage, App, Focus};
use crate::tui::components::modals::ActiveModal;

pub fn render_toolbar(frame: &mut Frame, area: Rect, app: &App) {
    if app.is_readonly() {
        let mut spans = vec![
            Span::styled(
                " READ-ONLY (disconnected) ",
                Style::default()
                    .fg(Color::White)
                    .bg(Color::Red)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " ↑↓/Shift+↑↓ scroll • e details • t todos • y/drag copy • q quit (editing disabled)",
                Style::default().fg(Color::Gray),
            ),
        ];
        if let Some(ref msg) = app.status_message {
            spans.push(Span::styled(
                format!("  [{msg}]"),
                Style::default().fg(Color::Yellow),
            ));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }

    let (badge, tips) = match &app.modal {
        ActiveModal::Revert(_) => (
            " REVERT ",
            " Enter/y confirm revert • ↑↓/jk scroll diff • Esc/n cancel",
        ),
        ActiveModal::ProjectPicker(_) => (
            " PROJECTS ",
            " Type to filter • ↑↓/Tab move • Enter select • Esc close",
        ),
        ActiveModal::Discussion(_) => (
            " DISCUSSION ",
            " Enter send • Shift+Enter newline • Drop image • Ctrl+x clear images • Shift+↑↓ scroll • Esc close",
        ),
        ActiveModal::Answers(_) if app.is_composing() => (
            " ANSWER ",
            " Enter submit • Shift+Enter newline • Ctrl+s send plan • Esc back",
        ),
        ActiveModal::Answers(_) => (
            " ANSWERS ",
            " ↑↓ move • Space/Enter/1-9 select • n freeform • Shift+↑↓/PgUp/PgDn scroll • y copy • Esc/e close",
        ),
        ActiveModal::TodoDetail(st) => {
            if st.editing_plan {
                (
                    " STEER PLAN ",
                    " Enter save & steer agent • Shift+Enter newline • Esc cancel",
                )
            } else {
                (
                    " TODO ",
                    " ↑↓ select child • Enter open • Backspace back • e edit plan & steer • Space status • Esc close",
                )
            }
        }
        ActiveModal::None => {
            if app.is_composing() {
                (
                    " ANSWER ",
                    " Enter submit • Shift+Enter newline • Ctrl+s send plan • Esc back",
                )
            } else if app.zoomed {
                (
                    " ZOOMED ",
                    " z/Esc restore • Shift+↑↓ scroll • y/drag copy • Tab panel • i discussion • S send plan • q quit",
                )
            } else if app.is_welcome_screen() && app.focus != Focus::Project {
                (
                    " WELCOME ",
                    " ↑↓ move • Enter/Space/1-9/click open worktree • p projects • Tab header • q quit",
                )
            } else if app.focus == Focus::Project {
                (
                    " PROJECT ",
                    " Enter/Space/↓ switch project • Tab next • w switch worktree • S send plan • q quit",
                )
            } else if app.focus == Focus::Worktrees {
                (
                    " WORKTREES ",
                    " ←→/Space switch worktree • o open more • x close tab • Enter/↓ enter board • p projects • q quit",
                )
            } else if app.focus == Focus::ActionLog {
                (
                    " ACTION LOG ",
                    " ↑↓ select checkpoint • Enter/r revert • Shift+↑↓ scroll • y/drag copy • Tab panel • i discussion • S send plan • q quit",
                )
            } else if app.active_page == ActivePage::Todos && app.focus == Focus::Question {
                (
                    " TODOS ",
                    " ↑↓ move • →/← unwrap • E/C all • Enter open • e steer • Space status • s steps • 1 Summary • 3 Q&A • q quit",
                )
            } else {
                (
                    " NORMAL ",
                    " 1 Summary • 2 Todos • 3 Q&A • ↑↓ move • Enter open • n freeform • p projects • S send plan • i discussion • q quit",
                )
            }
        }
    };
    let badge_style = if app.modal.revert_seq().is_some() || app.modal.is_project_picker() {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Magenta)
            .add_modifier(Modifier::BOLD)
    } else if app.modal.is_discussion() || app.is_composing() {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    };
    let mut spans = vec![
        Span::styled(badge, badge_style),
        Span::styled(tips, Style::default().fg(Color::Gray)),
    ];
    if let Some(ref msg) = app.status_message {
        spans.push(Span::styled(
            format!("  [{msg}]"),
            Style::default().fg(Color::Yellow),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
