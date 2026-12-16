/// Renders Mermaid diagrams (`flowchart`/`graph`, `sequenceDiagram`, etc.) to Unicode box-drawing
/// text via `mermaid-text`. Returns `None` on unsupported/unparseable syntax so callers fall back
/// cleanly to raw `syntect`-highlighted source.
pub fn render_mermaid(source: &str) -> Option<Vec<String>> {
    let rendered = mermaid_text::render(source).ok()?;
    let lines: Vec<String> = rendered.lines().map(ToOwned::to_owned).collect();
    if lines.is_empty() {
        None
    } else {
        Some(lines)
    }
}
