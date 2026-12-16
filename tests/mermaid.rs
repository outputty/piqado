use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use piqado::tui::app::App;
use piqado::tui::markdown::render_markdown;
use piqado::tui::mermaid::render_mermaid;

#[test]
fn renders_flowchart_and_sequence_diagram_and_toggles_raw_on_m_and_fallbacks_cleanly() {
    let flow = "flowchart LR\n  A[Client] --> B[Daemon]";
    let rendered_flow = render_mermaid(flow).expect("flowchart should render");
    let joined_flow = rendered_flow.join("\n");
    assert!(joined_flow.contains("┌"));
    assert!(joined_flow.contains("Client"));
    assert!(joined_flow.contains("Daemon"));
    assert!(joined_flow.contains("▶"));

    let seq = "sequenceDiagram\n  participant TUI\n  participant Daemon\n  TUI->>Daemon: POST /rpc";
    let rendered_seq = render_mermaid(seq).expect("sequenceDiagram should render");
    let joined_seq = rendered_seq.join("\n");
    assert!(joined_seq.contains("TUI"));
    assert!(joined_seq.contains("Daemon"));
    assert!(joined_seq.contains("POST /rpc"));

    // Unsupported diagram syntax falls back to None (raw highlighted source)
    let unsupported = "gantt\n  title A Gantt\n  section S\n  Task :a1, 2026-01-01, 3d";
    assert!(render_mermaid(unsupported).is_none());

    let md = format!("```mermaid\n{flow}\n```");
    let lines_diagram = render_markdown(&md, false);
    let text_diagram: String = lines_diagram
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text_diagram.contains("┌"));

    // Pressing `m` in App toggles show_raw_mermaid
    let mut app = App::new(Vec::new());
    assert!(!app.show_raw_mermaid);
    app.handle_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
    assert!(app.show_raw_mermaid);

    let lines_raw = render_markdown(&md, app.show_raw_mermaid);
    let text_raw: String = lines_raw
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text_raw.contains("flowchart LR"));
    assert!(!text_raw.contains("┌"));
}
