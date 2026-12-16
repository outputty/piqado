/// Renders Mermaid diagrams (`flowchart`/`graph`, `sequenceDiagram`, etc.) to Unicode box-drawing
/// text via `mermaid-text`. Returns `None` on unsupported/unparseable syntax so callers fall back
/// cleanly to raw `syntect`-highlighted source.
pub fn render_mermaid(source: &str) -> Option<Vec<String>> {
    render_mermaid_with_width(source, None)
}

/// Width-aware Mermaid renderer: passes `max_width` to `mermaid_text::render_with_width`,
/// automatically switches horizontal `LR`/`RL` flowcharts to vertical `TD` when they still
/// exceed `max_width`, and trims any remaining overflowing line so terminal line-wrapping
/// never shatters box-drawing alignment.
pub fn render_mermaid_with_width(source: &str, max_width: Option<usize>) -> Option<Vec<String>> {
    let mut rendered = mermaid_text::render_with_width(source, max_width).ok()?;
    if let Some(limit) = max_width {
        let widest = rendered
            .lines()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0);
        if widest > limit {
            if let Some(vertical_src) = horizontal_to_vertical(source) {
                if let Ok(vert) = mermaid_text::render_with_width(&vertical_src, max_width) {
                    let vert_widest = vert.lines().map(|l| l.chars().count()).max().unwrap_or(0);
                    if vert_widest < widest {
                        rendered = vert;
                    }
                }
            }
        }
    }

    let lines: Vec<String> = rendered
        .lines()
        .map(|l| match max_width {
            Some(limit) if limit > 0 && l.chars().count() > limit => {
                l.chars().take(limit).collect()
            }
            _ => l.to_owned(),
        })
        .collect();
    if lines.is_empty() {
        None
    } else {
        Some(lines)
    }
}

fn horizontal_to_vertical(source: &str) -> Option<String> {
    let mut lines = source.lines();
    let first = lines.next()?;
    let trimmed = first.trim_start();
    let rewritten = if let Some(rest) = trimmed
        .strip_prefix("flowchart LR")
        .or_else(|| trimmed.strip_prefix("flowchart RL"))
    {
        format!("flowchart TD{rest}")
    } else {
        let rest = trimmed
            .strip_prefix("graph LR")
            .or_else(|| trimmed.strip_prefix("graph RL"))?;
        format!("graph TD{rest}")
    };
    let mut out = vec![rewritten];
    out.extend(lines.map(ToOwned::to_owned));
    Some(out.join("\n"))
}
