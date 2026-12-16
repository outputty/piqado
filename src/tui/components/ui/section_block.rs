use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Ensures a single blank separator line precedes a new section when `lines` is non-empty.
pub fn push_blank_if_needed(lines: &mut Vec<Line<'static>>) {
    if lines
        .last()
        .is_some_and(|l| !l.spans.is_empty() && !l.to_string().trim().is_empty())
    {
        lines.push(Line::from(""));
    }
}

/// Appends a left-aligned markdown section: blank separator, bold header, and markdown body.
pub fn push_markdown_section(
    lines: &mut Vec<Line<'static>>,
    title: &str,
    header_color: Color,
    markdown: &str,
    show_raw_mermaid: bool,
    max_width: Option<usize>,
) {
    push_blank_if_needed(lines);
    lines.push(Line::from(Span::styled(
        title.to_string(),
        Style::default()
            .fg(header_color)
            .add_modifier(Modifier::BOLD),
    )));
    lines.extend(crate::tui::markdown::render_markdown_with_width(
        markdown,
        show_raw_mermaid,
        max_width,
    ));
    push_blank_if_needed(lines);
}

/// Appends a left-aligned code section: blank separator, bold header, and highlighted code block.
pub fn push_code_section(
    lines: &mut Vec<Line<'static>>,
    title: &str,
    header_color: Color,
    code: &str,
    lang: Option<&str>,
) {
    push_blank_if_needed(lines);
    lines.push(Line::from(Span::styled(
        title.to_string(),
        Style::default()
            .fg(header_color)
            .add_modifier(Modifier::BOLD),
    )));
    lines.extend(crate::tui::markdown::highlight_code(code, lang));
    push_blank_if_needed(lines);
}
