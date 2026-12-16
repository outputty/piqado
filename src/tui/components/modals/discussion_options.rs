use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::tui::app::App;

/// Renders the popped-up `Choose an answer` panel directly above the Discussion input box,
/// auto-highlighting the active option and registering full-row click targets.
pub fn render_discussion_options(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    msg_idx: usize,
    choices: &[String],
) {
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
        .discussion_choice_idx()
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
