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

    let raw_lines: Vec<String> = rendered
        .lines()
        .map(|l| match max_width {
            Some(limit) if limit > 0 && l.chars().count() > limit => {
                l.chars().take(limit).collect()
            }
            _ => l.to_owned(),
        })
        .collect();
    let lines = compact_vertical_connectors(raw_lines);
    if lines.is_empty() {
        None
    } else {
        Some(lines)
    }
}

/// Collapses runs of identical pure-vertical connector lines (containing only spaces and `│`/`|`)
/// to a single line so vertical (`TD`/`TB`) Mermaid graphs stay compact instead of vertically stretched.
fn compact_vertical_connectors(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        let is_connector = line.chars().any(|c| c == '│' || c == '|')
            && line.chars().all(|c| c == ' ' || c == '│' || c == '|');
        if is_connector && out.last().is_some_and(|prev| prev == &line) {
            continue;
        }
        out.push(line);
    }
    out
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
