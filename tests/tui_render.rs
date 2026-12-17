use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use piqado::board::{
    AnswerBy, AskInput, MessageFrom, QuestionBoard, QuestionOption, ThreadMessage, TicketSummary,
};
use piqado::store::BoardRecord;
use piqado::tui::app::{ActivePage, App, Focus};
use piqado::tui::render;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn sample_records() -> Vec<BoardRecord> {
    let mut b1 = QuestionBoard::new();
    b1.ask(AskInput {
        section: Some("Export".into()),
        preamble: Some("Exporting workspace data.".into()),
        question: "Which formats?".into(),
        description: Some("Pick output formats.\n```rust\nlet x = 42;\n```".into()),
        example: Some("const out = format(\"csv\");".into()),
        options: vec![
            QuestionOption {
                label: "CSV".into(),
                detail: Some("Plain text".into()),
                context: Some("Best for spreadsheets and simple UNIX pipelines.".into()),
            },
            QuestionOption {
                label: "Parquet".into(),
                detail: Some("Columnar".into()),
                context: Some("Compact binary format for analytics.".into()),
            },
            QuestionOption {
                label: "JSON".into(),
                detail: None,
                context: None,
            },
        ],
        multiple: true,
        exclusive: vec![vec!["A".into(), "B".into()]],
        ..Default::default()
    })
    .unwrap();
    b1.ask(AskInput {
        parent: Some("Q1".into()),
        question: "Include headers?".into(),
        ..Default::default()
    })
    .unwrap();
    b1.finalize("Q1a", "yes", None, AnswerBy::User).unwrap();
    b1.add_message(
        "Q1",
        ThreadMessage {
            from: MessageFrom::Agent,
            text: "Pick a delimiter?".into(),
            at: None,
            summary: Some("clarified delimiter".into()),
            summary_shape: None,
            choices: Some(vec!["Comma".into(), "Tab".into()]),
            multiple: Some(false),
            picked: None,
            images: Vec::new(),
        },
    )
    .unwrap();
    b1.write_summary(
        vec![TicketSummary {
            title: "Export engine".into(),
            url: Some("https://github.com/org/repo/issues/10".into()),
            problem: "No export".into(),
            solution: "Add CSV/JSON export".into(),
            end_state: Some("Users can export".into()),
            architecture: Some("```mermaid\nflowchart LR\n  A[CLI] --> B[Exporter]\n```".into()),
            before: Some("fn old() {}".into()),
            after: Some("fn new() {}".into()),
            language: Some("rust".into()),
        }],
        Some("Export".into()),
    );
    b1.add_steer("Keep CSV fast");

    let mut r1 = BoardRecord::fresh(Path::new("/tmp/alpha"), "alpha-1".into()).unwrap();
    r1.apply_board(&b1);

    let mut r2 = BoardRecord::fresh(Path::new("/tmp/beta"), "beta-2".into()).unwrap();
    r2.updated_at = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    vec![r1, r2]
}

#[test]
fn renders_sidebar_question_section_summary_and_narrow_autocollapse() {
    let mut app = App::new(sample_records());
    app.active_page = ActivePage::Question("Q1".into());
    // Select option A so B shows (excluded by A)
    let q1 = app
        .current_board()
        .unwrap()
        .to_board()
        .get("Q1")
        .unwrap()
        .clone();
    app.toggle_option(&q1, 0);

    // Wide render (120x35): sidebar visible with workspaces, ★ Summary, § Export, Q1, Q1a, Hide answered
    let mut term = Terminal::new(TestBackend::new(120, 35)).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt = buffer_text(&term);
    assert!(txt.contains("alpha"));
    assert!(txt.contains("main"));
    assert!(txt.contains("[+1]"));
    assert!(txt.contains("★ Summary"));
    assert!(txt.contains("§ Export"));
    assert!(txt.contains("Q1"));
    assert!(txt.contains("Q1a"));
    assert!(txt.contains("Hide answered"));
    assert!(txt.contains("Export > Q1"));
    assert!(txt.contains("(excluded by A)"));
    assert!(!txt.contains("[Answer]"));
    assert!(!txt.contains("[Undo]"));
    assert!(txt.contains("Freeform answer"));
    assert!(txt.contains("Action Log"));
    assert!(txt.contains("Send Plan (S)"));

    // Pressing `p` opens the Project & Workspace Switcher modal showing all projects (`alpha`, `beta`)
    app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert!(app.modal.is_project_picker());
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_proj = buffer_text(&term);
    assert!(txt_proj.contains("Projects  ["));
    assert!(txt_proj.contains("alpha"));
    assert!(txt_proj.contains("beta"));
    // Typing filters to `beta` and Enter switches to it; Esc/switch back to `alpha`
    for ch in "bet".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.modal.is_project_picker());
    assert_eq!(app.active_project_name().as_deref(), Some("beta"));
    assert!(app.is_welcome_screen());
    // Pressing Enter on the Welcome screen opens beta's worktree
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.is_welcome_screen());
    assert_eq!(app.current_board().unwrap().project_name(), "beta");
    app.select_board(0);
    app.active_page = ActivePage::Question("Q1".into());
    term.draw(|f| render(f, &mut app)).unwrap();

    // Wide layout puts Action Log on the right of Answers; Discussion is hidden by default
    let wide_ans = app.layout.answers_area.unwrap();
    let wide_log = app.layout.action_log_area.unwrap();
    assert!(wide_log.x >= wide_ans.x + wide_ans.width);
    assert!(app.layout.discussion_window_area.is_none());

    // Pressing `i` opens the worktree-based Discussion window with dimmed backdrop; `Esc` closes it
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    assert!(app.modal.is_discussion());
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_disc = buffer_text(&term);
    assert!(app.layout.discussion_window_area.is_some());
    assert!(txt_disc.contains("Discussion — alpha/main"));
    assert!(txt_disc.contains("Keep CSV fast"));
    // Background cell outside modal is dimmed
    assert!(term.backend().buffer()[(0, 0)]
        .modifier
        .contains(ratatui::style::Modifier::DIM));
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.modal.is_discussion());

    // Freeform answer field expands up to 5 content lines (height 7) on Shift+Enter, then caps
    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    for _ in 0..7 {
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    }
    assert_eq!(app.composer_height_for(&app.answer_draft_key()), 7);
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    // Tab rotates through active panels and `z` zooms ActionLog full screen
    assert_eq!(app.focus, Focus::Answers);
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::ActionLog);
    app.handle_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
    assert!(app.zoomed);
    term.draw(|f| render(f, &mut app)).unwrap();
    assert_eq!(app.layout.action_log_area.unwrap().width, 120);
    assert!(app.layout.question_area.is_none());
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.zoomed);

    // Pressing `y` copies active container contents cleanly without box-drawing borders
    app.focus = Focus::Question;
    term.draw(|f| render(f, &mut app)).unwrap();
    let copy_act = app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
    match copy_act {
        Some(piqado::tui::app::TuiAction::CopyText(copied)) => {
            assert!(copied.contains("Q1: Which formats?"));
            assert!(!copied.contains('│'));
            assert!(!copied.contains('┌'));
        }
        other => panic!("expected CopyText, got {other:?}"),
    }

    // Hide answered hides Q1a (which is final)
    app.hide_answered = true;
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_hidden = buffer_text(&term);
    assert!(!txt_hidden.contains("Q1a"));

    // Narrow render (< 80 cols) auto-collapses sidebar and moves Action Log below Answers
    let mut narrow = Terminal::new(TestBackend::new(60, 25)).unwrap();
    narrow.draw(|f| render(f, &mut app)).unwrap();
    let txt_narrow = buffer_text(&narrow);
    assert!(!txt_narrow.contains("Hide answered"));
    assert!(txt_narrow.contains("Export > Q1"));
    let narrow_ans = app.layout.answers_area.unwrap();
    let narrow_log = app.layout.action_log_area.unwrap();
    assert!(narrow_log.y >= narrow_ans.y + narrow_ans.height);

    // Section page
    app.active_page = ActivePage::Section("Export".into());
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_sec = buffer_text(&term);
    assert!(txt_sec.contains("§ Export"));
    assert!(txt_sec.contains("Exporting workspace data."));

    // Summary page
    app.active_page = ActivePage::Summary;
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_sum = buffer_text(&term);
    assert!(txt_sum.contains("★ Summary"));
    assert!(txt_sum.contains("Export engine"));
    assert!(txt_sum.contains("Problem"));
    assert!(txt_sum.contains("Solution"));
    assert!(txt_sum.contains("Before"));
    assert!(txt_sum.contains("After"));
    // Steering messages appear when opening the Discussion window on Summary
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_sum_disc = buffer_text(&term);
    assert!(txt_sum_disc.contains("Keep CSV fast"));
}

#[test]
fn expanded_answers_modal_unwraps_details_and_supports_selection_and_freeform() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use piqado::tui::app::TuiAction;

    let mut app = App::new(sample_records());
    app.active_page = ActivePage::Question("Q1".into());
    let mut term = Terminal::new(TestBackend::new(120, 35)).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();

    // Initially closed
    assert!(!app.modal.is_answers());
    assert!(app.layout.answers_modal_area.is_none());

    // Pressing `e` opens the Expanded Answers modal with dimmed backdrop and unwrapped paragraphs
    app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
    assert!(app.modal.is_answers());
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt = buffer_text(&term);
    assert!(app.layout.answers_modal_area.is_some());
    assert!(txt.contains("Answers — Q1"));
    assert!(txt.contains("A. CSV"));
    assert!(txt.contains("Plain text"));
    assert!(txt.contains("Best for spreadsheets and simple UNIX pipelines."));
    assert!(txt.contains("B. Parquet"));
    assert!(txt.contains("Columnar"));
    assert!(txt.contains("Compact binary format for analytics."));
    assert!(txt.contains("C. JSON"));
    assert!(txt.contains("Freeform answer"));
    assert!(term.backend().buffer()[(0, 0)]
        .modifier
        .contains(ratatui::style::Modifier::DIM));

    // Selecting option A inside the modal via Space persists answer
    let act = app
        .handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE))
        .expect("Space in answers modal should toggle and emit Answer");
    assert_eq!(app.selected_for("Q1"), &[0]);
    assert!(matches!(act, TuiAction::Answer { ref answer, .. } if answer == "A. CSV"));

    // Clicking option C heading inside the modal selects C as well (multi-select)
    term.draw(|f| render(f, &mut app)).unwrap();
    let opt_c_rect = app
        .layout
        .answers_modal_option_rows
        .iter()
        .find(|&&(_, idx)| idx == 2)
        .expect("option C heading row should be clickable")
        .0;
    let click_act = app
        .handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: opt_c_rect.x + 2,
            row: opt_c_rect.y,
            modifiers: KeyModifiers::NONE,
        })
        .expect("clicking option heading in modal should toggle option");
    assert_eq!(app.selected_for("Q1"), &[0, 2]);
    assert!(matches!(click_act, TuiAction::Answer { .. }));

    // Pressing `n` enters freeform input inside the modal; Enter submits and returns to modal browse
    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    assert!(app.is_composing());
    for ch in "use gzip".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    let freeform_act = app
        .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .expect("Enter in modal freeform composer should submit");
    assert!(app.modal.is_answers());
    assert!(!app.is_composing());
    match freeform_act {
        TuiAction::Answer { notes, .. } => assert_eq!(notes.as_deref(), Some("use gzip")),
        other => panic!("expected Answer with notes, got {other:?}"),
    }

    // Pressing Esc closes the modal
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.modal.is_answers());

    // Re-open and click outside the modal to close it
    app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
    term.draw(|f| render(f, &mut app)).unwrap();
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    });
    assert!(!app.modal.is_answers());
}

#[test]
fn dragging_panel_borders_resizes_sidebar_question_answers_and_action_log() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use piqado::tui::app::ResizeHandle;

    let mut app = App::new(sample_records());
    app.active_page = ActivePage::Question("Q1".into());
    let mut term = Terminal::new(TestBackend::new(140, 36)).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();

    // 1. Drag Sidebar right border left to shrink sidebar
    let sb_before = app.layout.sidebar_area.width;
    let sb_handle = app
        .layout
        .resize_handles
        .iter()
        .find(|&&(_, h)| h == ResizeHandle::Sidebar)
        .expect("sidebar resize handle should exist")
        .0;
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: sb_handle.x,
        row: sb_handle.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.active_resize, Some(ResizeHandle::Sidebar));
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: 21,
        row: sb_handle.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: 21,
        row: sb_handle.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.active_resize, None);
    term.draw(|f| render(f, &mut app)).unwrap();
    assert!(app.layout.sidebar_area.width < sb_before);

    // 2. Drag Question/Answers border upward to make Answers taller and Question shorter
    let q_h_before = app.layout.question_area.unwrap().height;
    let qa_handle = app
        .layout
        .resize_handles
        .iter()
        .find(|&&(_, h)| h == ResizeHandle::QuestionVsAnswers)
        .expect("question/answers resize handle should exist")
        .0;
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: qa_handle.x + 4,
        row: qa_handle.y,
        modifiers: KeyModifiers::NONE,
    });
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: qa_handle.x + 4,
        row: qa_handle.y.saturating_sub(5),
        modifiers: KeyModifiers::NONE,
    });
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: qa_handle.x + 4,
        row: qa_handle.y.saturating_sub(5),
        modifiers: KeyModifiers::NONE,
    });
    term.draw(|f| render(f, &mut app)).unwrap();
    assert!(app.layout.question_area.unwrap().height < q_h_before);

    // 3. Drag Main/ActionLog border to resize Action Log column
    let log_w_before = app.layout.action_log_area.unwrap().width;
    let log_handle = app
        .layout
        .resize_handles
        .iter()
        .find(|&&(_, h)| h == ResizeHandle::MainVsLogHorizontal)
        .expect("main/log resize handle should exist")
        .0;
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: log_handle.x,
        row: log_handle.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: log_handle.x.saturating_sub(15),
        row: log_handle.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: log_handle.x.saturating_sub(15),
        row: log_handle.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    term.draw(|f| render(f, &mut app)).unwrap();
    assert!(app.layout.action_log_area.unwrap().width > log_w_before);

    // 4. Pressing `=` resets panel sizes to defaults
    app.handle_key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::NONE));
    assert_eq!(app.sidebar_width, 32);
    assert_eq!(app.main_col_pct, 65);
    assert_eq!(app.answers_height, None);
}

#[test]
fn header_project_tab_open_worktrees_and_activity_sorting() {
    let now = chrono::Utc::now();
    let base = sample_records().remove(0);
    let mut b_old = base.clone();
    b_old.workspace_dir = "/tmp/demo-proj/.worktrees/wt-older".into();
    b_old.workspace_key = "wt-older-key".into();
    b_old.updated_at = (now - chrono::Duration::hours(3)).to_rfc3339();

    let mut b_recent = base.clone();
    b_recent.workspace_dir = "/tmp/demo-proj/.worktrees/wt-recent".into();
    b_recent.workspace_key = "wt-recent-key".into();
    b_recent.updated_at = (now - chrono::Duration::minutes(2)).to_rfc3339();

    let mut b_other = base;
    b_other.workspace_dir = "/tmp/other-proj/.worktrees/wt-other".into();
    b_other.workspace_key = "wt-other-key".into();
    b_other.updated_at = (now - chrono::Duration::days(2)).to_rfc3339();

    let mut app = App::new(vec![b_old, b_recent, b_other]);
    // Most recently active board (`wt-recent`) is selected and opened by default
    assert_eq!(app.active_workspace_idx, 1);
    assert!(!app.is_welcome_screen());
    assert_eq!(app.open_worktrees_for_active_project().len(), 1);
    let wts = app.active_project_worktrees();
    assert_eq!(wts.len(), 2);
    assert_eq!(wts[0].name, "wt-recent");
    assert_eq!(wts[1].name, "wt-older");

    let groups = app.projects();
    assert_eq!(groups[0].name, "demo-proj");
    assert_eq!(groups[0].workspaces[0].name, "wt-recent");
    assert_eq!(groups[0].workspaces[1].name, "wt-older");
    assert_eq!(groups[1].name, "other-proj");

    let backend = TestBackend::new(140, 36);
    let mut term = Terminal::new(backend).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();
    let header_row: String = (0..140)
        .map(|x| term.backend().buffer()[(x, 0)].symbol())
        .collect();
    // No "piqado" branding at top-left
    assert!(
        !header_row.trim_start().starts_with("piqado"),
        "top-left should not show piqado badge: {header_row}"
    );
    // Project name at top-left, open worktree next to it with relative timestamp
    assert!(header_row.contains("demo-proj"), "header: {header_row}");
    assert!(header_row.contains("wt-recent"), "header: {header_row}");
    assert!(header_row.contains("2m"), "header: {header_row}");
    // Other project's worktree is NOT in this project's worktree tab bar
    assert!(!header_row.contains("wt-other"), "header: {header_row}");

    // Tab into Focus::Project (Answers -> ActionLog -> Project) and press Enter to open Projects list
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::ActionLog);
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::Project);
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.modal.is_project_picker());
    term.draw(|f| render(f, &mut app)).unwrap();
    let picker_txt = buffer_text(&term);
    // All projects are listed in the project picker
    assert!(picker_txt.contains("demo-proj"));
    assert!(picker_txt.contains("other-proj"));

    // Select `other-proj` (which has 0 open worktrees yet) -> shows single-container Welcome screen!
    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.modal.is_project_picker());
    assert_eq!(app.active_project_name().as_deref(), Some("other-proj"));
    assert!(app.is_welcome_screen());

    term.draw(|f| render(f, &mut app)).unwrap();
    let welcome_txt = buffer_text(&term);
    assert!(welcome_txt.contains("other-proj — Select a Worktree"));
    assert!(welcome_txt.contains("No open worktrees in other-proj"));
    assert!(welcome_txt.contains("wt-other"));
    assert!(app.layout.welcome_area.is_some());
    assert_eq!(app.layout.welcome_rows.len(), 1);

    // Press Enter on the Welcome screen -> opens `wt-other` and exits Welcome screen
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.is_welcome_screen());
    assert_eq!(app.active_workspace_idx, 2);
    assert_eq!(app.current_board().unwrap().project_name(), "other-proj");

    // Remote focus (e.g. clicking pi-piqado extension panel) opens `wt-older` in `demo-proj` and makes it active
    let boards_snapshot = app.boards.clone();
    app.focus_workspace(boards_snapshot, "wt-older-key", None);
    assert!(!app.is_welcome_screen());
    assert_eq!(app.active_project_name().as_deref(), Some("demo-proj"));
    assert_eq!(app.active_workspace_idx, 0);
    assert_eq!(app.open_worktrees_for_active_project().len(), 2);

    // Focus::Worktrees switches between open worktrees of `demo-proj`; Tab moves cleanly to Sidebar
    app.focus = Focus::Project;
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::Worktrees);
    app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert_eq!(app.active_workspace_idx, 1); // switched to wt-recent
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::Sidebar);
    assert_eq!(app.active_workspace_idx, 1);
}

#[test]
fn summary_before_after_padding_and_clickable_pr_urls() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use piqado::tui::app::TuiAction;

    let mut board = QuestionBoard::new();
    board.write_summary(
        vec![TicketSummary {
            title: "Idiomatic Ratatui TUI State Machine".into(),
            url: Some("https://github.com/outputty/piqado/pull/12".into()),
            problem: "Loose boolean flags allowed invalid states.".into(),
            solution: "Introduced InputMode enum and tui-textarea-2.".into(),
            end_state: None,
            architecture: None,
            before: Some(
                "pub composer_focused: bool,\npub drafts: HashMap<String, String>,".into(),
            ),
            after: Some("pub mode: InputMode,\npub drafts: HashMap<String, TextArea>,".into()),
            language: Some("rust".into()),
        }],
        Some("Q1".into()),
    );
    let mut records = sample_records();
    records[0].apply_board(&board);

    let mut app = App::new(records);
    app.active_page = ActivePage::Summary;
    let mut term = Terminal::new(TestBackend::new(120, 32)).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();

    // Check rendered lines inside the summary container for padding around Before/After.
    let q_area = app.layout.question_area.unwrap();
    let rows: Vec<String> = (q_area.y + 1..q_area.y + q_area.height - 1)
        .map(|y| {
            (q_area.x + 1..q_area.x + q_area.width - 1)
                .map(|x| term.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect();

    let title_idx = rows
        .iter()
        .position(|r| r.contains("■ Idiomatic Ratatui TUI State Machine"))
        .unwrap();
    let prob_idx = rows.iter().position(|r| r.trim() == "Problem").unwrap();
    let sol_idx = rows.iter().position(|r| r.trim() == "Solution").unwrap();
    let before_idx = rows.iter().position(|r| r.trim() == "Before").unwrap();
    let before_code_idx = rows
        .iter()
        .position(|r| r.contains("pub composer_focused"))
        .unwrap();
    let after_idx = rows.iter().position(|r| r.trim() == "After").unwrap();
    let after_code_idx = rows
        .iter()
        .position(|r| r.contains("pub mode: InputMode"))
        .unwrap();

    // Summary title bar formats timestamp as YYYY-MM-DD HH:mm (no RFC3339 T/+00:00)
    let top_border: String = (q_area.x..q_area.x + q_area.width)
        .map(|x| term.backend().buffer()[(x, q_area.y)].symbol())
        .collect();
    assert!(
        top_border.contains("updated after Q1 at "),
        "top_border: {top_border}"
    );
    assert!(
        !top_border.contains("+00:00") && !top_border.contains('T'),
        "expected YYYY-MM-DD HH:mm timestamp, got: {top_border}"
    );

    // Sections are left-aligned with the top ticket header `■ ...`
    let title_col = rows[title_idx].find('■').unwrap();
    assert_eq!(rows[prob_idx].find("Problem").unwrap(), title_col);
    assert_eq!(rows[sol_idx].find("Solution").unwrap(), title_col);
    assert_eq!(rows[before_idx].find("Before").unwrap(), title_col);
    assert_eq!(rows[after_idx].find("After").unwrap(), title_col);

    // Blank line separators between Problem, Solution, Before, and After sections
    assert!(
        rows[prob_idx - 1].trim().is_empty(),
        "expected blank row before Problem, got {:?}",
        rows[prob_idx - 1]
    );
    assert!(
        rows[sol_idx - 1].trim().is_empty(),
        "expected blank row before Solution, got {:?}",
        rows[sol_idx - 1]
    );
    assert!(before_idx >= sol_idx + 2, "rows:\n{}", rows.join("\n"));
    assert!(
        rows[before_idx - 1].trim().is_empty(),
        "expected blank row before Before, got {:?}",
        rows[before_idx - 1]
    );
    assert!(
        after_idx >= before_code_idx + 3,
        "rows:\n{}",
        rows.join("\n")
    );
    assert!(
        rows[after_idx - 1].trim().is_empty(),
        "expected blank row before After, got {:?}",
        rows[after_idx - 1]
    );
    // Code lines are indented cleanly under Before/After headers
    let before_col = rows[before_idx].find("Before").unwrap();
    let before_code_col = rows[before_code_idx].find("pub composer_focused").unwrap();
    assert!(
        before_code_col > before_col,
        "Before code should be indented past label"
    );
    let after_col = rows[after_idx].find("After").unwrap();
    let after_code_col = rows[after_code_idx].find("pub mode: InputMode").unwrap();
    assert!(
        after_code_col > after_col,
        "After code should be indented past label"
    );

    // PR URL is registered as a clickable link and clicking it emits TuiAction::OpenUrl.
    assert_eq!(app.layout.url_links.len(), 1);
    let (url_rect, url) = app.layout.url_links[0].clone();
    assert_eq!(url, "https://github.com/outputty/piqado/pull/12");

    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: url_rect.x + 2,
        row: url_rect.y,
        modifiers: KeyModifiers::NONE,
    };
    let act = app.handle_mouse(click);
    assert_eq!(
        act,
        Some(TuiAction::OpenUrl(
            "https://github.com/outputty/piqado/pull/12".into()
        ))
    );

    // When content overflows vertically, the scrollbar renders in subtle DarkGray (not white).
    let mut short = Terminal::new(TestBackend::new(120, 14)).unwrap();
    short.draw(|f| render(f, &mut app)).unwrap();
    let short_q = app.layout.question_area.unwrap();
    // Scrollbar sits on the rightmost inner column (border=1, right padding=2 -> x + width - 4).
    let sb_x = short_q.x + short_q.width - 4;
    let sb_cell = &short.backend().buffer()[(sb_x, short_q.y + 2)];
    assert!(
        matches!(sb_cell.symbol(), "┃" | "│"),
        "expected subtle scrollbar glyph, got {:?}",
        sb_cell.symbol()
    );
    assert_eq!(sb_cell.fg, ratatui::style::Color::DarkGray);
}

#[test]
fn discussion_options_popup_activates_first_answer_and_submits_with_arrows_enter() {
    let mut rec = sample_records().remove(0);
    let mut board = rec.to_board();
    board.add_steer("ask me something");
    board.add_discussion_reply_with_choices(
        piqado::board::MessageFrom::Agent,
        "Which unanswered board question would you like to focus on next?",
        Some(vec![
            "Answer Q1".to_string(),
            "Answer Q3".to_string(),
            "Drop both".to_string(),
        ]),
    );
    rec.apply_board(&board);

    let mut app = App::new(vec![rec]);
    app.open_discussion();

    let mut terminal = Terminal::new(TestBackend::new(120, 32)).unwrap();
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let txt = buffer_text(&terminal);
    assert!(txt.contains("Choose an answer"));
    assert!(txt.contains("▸ 1. Answer Q1"));
    assert!(txt.contains("  2. Answer Q3"));
    assert!(txt.contains("  3. Drop both"));
    assert_eq!(app.discussion_choice_idx(), 0);

    // Down selects the second option; Enter immediately submits it
    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(app.discussion_choice_idx(), 1);
    let act = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        act,
        Some(piqado::tui::app::TuiAction::PickDiscussionChoice {
            workspace_dir: std::path::PathBuf::from("/tmp/alpha"),
            index: 3,
            choice: "Answer Q3".to_string(),
        })
    );
}

#[test]
fn workspace_state_isolation_and_markdown_cache() {
    let boards = sample_records();
    let mut app = App::new(boards);

    // Select option 0 on Q1 in worktree 0 (alpha)
    app.select_board(0);
    app.set_active_page(ActivePage::Question("Q1".into()));
    let q1_alpha = app
        .current_board()
        .unwrap()
        .to_board()
        .get("Q1")
        .unwrap()
        .clone();
    app.toggle_option(&q1_alpha, 0);
    assert_eq!(app.selected_for("Q1"), &[0]);

    // Switching to worktree 1 (beta) must not leak alpha's Q1 selection
    app.select_board(1);
    assert!(app.selected_for("Q1").is_empty());

    // Returning to worktree 0 preserves alpha's Q1 selection
    app.select_board(0);
    assert_eq!(app.selected_for("Q1"), &[0]);

    // ActiveModal enforces exclusivity: opening Discussion replaces Answers modal cleanly
    app.open_answers_modal();
    assert!(app.modal.is_answers());
    assert!(!app.modal.is_discussion());
    app.open_discussion();
    assert!(app.modal.is_discussion());
    assert!(!app.modal.is_answers());
    app.close_discussion();
    assert!(!app.modal.is_open());

    // Markdown renderer memoization returns identical output across repeated calls
    let md = "Paragraph\n\n```rust\nfn main() { println!(\"hi\"); }\n```\n";
    let first = piqado::tui::markdown::render_markdown_with_width(md, false, Some(60));
    let second = piqado::tui::markdown::render_markdown_with_width(md, false, Some(60));
    assert_eq!(first, second);
}

#[test]
fn v2_session_header_readonly_badge_and_hierarchical_todos_panel() {
    use piqado::domain::{
        DomainEvent, EventEnvelope, ExternalLink, Project, Session, SessionStatus, SyncState, Task,
        TodoItem, TodoKind, TodoStatus, UpsertProjectInput,
    };

    let project = Project::new(UpsertProjectInput {
        id: "proj-1".into(),
        name: "piqado".into(),
        repo_root: Some("/tmp/piqado".into()),
    })
    .unwrap();
    let mut session = Session::new("sess-1", "proj-1", Some("agent-1".into())).unwrap();
    session.active_task_id = Some("task-1".into());
    let task1 = Task::new("task-1", "proj-1", "Build Reactive TUI").unwrap();
    let task2 = Task::new("task-2", "proj-1", "Cut over Pi Extension").unwrap();

    let mut root_todo =
        TodoItem::new("td-1", "proj-1", "task-1", TodoKind::Ticket, "Ship #45").unwrap();
    root_todo.status = TodoStatus::InProgress;
    root_todo.pr_url = Some("https://github.com/outputty/piqado/pull/51".into());
    let mut child_todo = TodoItem::new(
        "td-2",
        "proj-1",
        "task-1",
        TodoKind::Step,
        "Render Todos panel",
    )
    .unwrap();
    child_todo.parent_id = Some("td-1".into());
    child_todo.blocked_by = vec!["td-1".into()];
    child_todo.external = Some(ExternalLink {
        provider: "github".into(),
        external_id: "GH-45".into(),
        external_url: None,
        etag: None,
        sync_state: SyncState::Conflict,
        last_synced_at: None,
    });

    let mut app = App::new(vec![]);
    app.v2.tasks.push(task2.clone());
    app.apply_v2_snapshot(
        Some(project),
        Some(session),
        Some(task1),
        vec![root_todo, child_todo],
        5,
    );
    app.set_active_page(ActivePage::Todos);

    let mut terminal = Terminal::new(TestBackend::new(160, 28)).unwrap();
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let txt = buffer_text(&terminal);
    assert!(txt.contains("piqado"));
    assert!(txt.contains("agent-1"));
    assert!(txt.contains("LIVE"));
    assert!(txt.contains("Build Reactive TUI"));
    assert!(txt.contains("★ Summary"));
    assert!(txt.contains("Todos (0/2)"));
    assert!(txt.contains("Q&A (0 open)"));
    assert!(txt.contains("#td-1 Ship #45 [ticket] (0/1)"));
    // Children stay collapsed until manually unwrapped
    assert!(!txt.contains("Render Todos panel"));

    // Manually unwrap td-1 to reveal child step
    app.v2.expanded_todos.insert("td-1".into());
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let txt_expanded = buffer_text(&terminal);
    assert!(txt_expanded.contains("#td-2 Render Todos panel [step]"));
    assert!(txt_expanded.contains("td-1"));
    assert!(txt_expanded.contains("!conflict"));

    // Task switch delta updates header immediately
    let switch_env = EventEnvelope::new(
        6,
        "proj-1",
        Some("sess-1".into()),
        Some("task-2".into()),
        DomainEvent::SessionActiveTaskChanged {
            project_id: "proj-1".into(),
            session_id: "sess-1".into(),
            task_id: Some("task-2".into()),
        },
    );
    assert_eq!(app.apply_v2_delta(&switch_env), Some("task-2".to_string()));
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let txt_switched = buffer_text(&terminal);
    assert!(txt_switched.contains("Cut over Pi Extension"));

    // Disconnect delta flips header + toolbar to READ-ONLY (disconnected)
    let ro_env = EventEnvelope::new(
        7,
        "proj-1",
        Some("sess-1".into()),
        None,
        DomainEvent::SessionStatusChanged {
            project_id: "proj-1".into(),
            session_id: "sess-1".into(),
            status: SessionStatus::ReadOnly,
        },
    );
    app.apply_v2_delta(&ro_env);
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let txt_ro = buffer_text(&terminal);
    assert!(txt_ro.contains("READ-ONLY (disconnected)"));
    assert!(txt_ro.contains("editing disabled"));
}
