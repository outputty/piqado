use std::fs;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use piqado::daemon::{spawn_daemon_task, DaemonClient};
use piqado::store::BoardRecord;
use piqado::tui::app::{ActivePage, App, TuiAction};
use piqado::tui::{execute_action, render};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use tempfile::TempDir;

#[tokio::test]
async fn keyboard_and_mouse_actions_update_daemon_and_preserve_drafts_on_sse() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("ws");
    fs::create_dir_all(&workspace).unwrap();

    let (addr, token, shutdown, handle) = spawn_daemon_task(data_dir.clone(), 0).await.unwrap();
    let client = DaemonClient::new(addr.to_string(), addr.port(), token, data_dir);

    client
        .rpc(
            "board.ask",
            serde_json::json!({
                "workspace_dir": workspace,
                "input": {
                    "question": "Pick DB?",
                    "options": [{ "label": "SQLite" }, { "label": "Postgres" }]
                }
            }),
        )
        .await
        .unwrap();

    let boards: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();

    let mut app = App::new(boards);
    app.active_page = ActivePage::Question("Q1".into());

    // Type a draft on Summary page, then switch back to Q1 and verify draft is preserved across SSE
    app.active_page = ActivePage::Summary;
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    for ch in "steer draft".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(app.current_draft(), "steer draft");

    app.active_page = ActivePage::Question("Q1".into());
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();

    // Mouse click on option 0 (SQLite) toggles selection visually and saves locally
    // WITHOUT polluting Discussion thread or Action Log!
    let opt0_rect = app.layout.option_rows[0].0;
    let act = app
        .handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: opt0_rect.x + 2,
            row: opt0_rect.y,
            modifiers: KeyModifiers::NONE,
        })
        .expect("clicking option should emit Answer action");
    assert_eq!(app.selected_for("Q1"), &[0]);
    assert!(matches!(act, TuiAction::Answer { .. }));
    execute_action(&client, act).await.unwrap();

    // Refresh boards (simulating SSE update) and verify:
    // - answer saved locally
    // - Discussion thread stays empty (answers do NOT show up in Discussion)
    // - Action Log stays empty (only session submissions create checkpoints)
    // - Summary draft is still preserved
    let boards_after: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(
        boards_after[0].questions[0].thread.is_empty(),
        "selecting an answer must not pollute Discussion thread"
    );
    assert!(
        boards_after[0].checkpoints.is_empty(),
        "selecting an answer must not create an Action Log checkpoint"
    );
    assert!(boards_after[0].has_unsent_changes());
    app.apply_boards(boards_after);
    assert_eq!(
        app.current_board().unwrap().questions[0].answer.as_deref(),
        Some("A. SQLite")
    );
    app.active_page = ActivePage::Summary;
    assert_eq!(app.current_draft(), "steer draft");

    // Keyboard `u` on Q1 sends Withdraw action
    app.active_page = ActivePage::Question("Q1".into());
    let undo_act = app
        .handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE))
        .expect("u should emit Withdraw");
    execute_action(&client, undo_act).await.unwrap();

    let boards_undone: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(boards_undone[0].questions[0].answer, None);

    // Keyboard `A` sends ArchiveBoard action
    let arch_act = app
        .handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT))
        .expect("A should emit ArchiveBoard");
    execute_action(&client, arch_act).await.unwrap();

    let boards_arch: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(boards_arch[0].questions.is_empty());

    // Keyboard Down -> Enter selects and submits option B directly
    client
        .rpc(
            "board.ask",
            serde_json::json!({
                "workspace_dir": workspace,
                "input": {
                    "section": "Runtime",
                    "question": "Pick runtime?",
                    "options": [{ "label": "Tokio" }, { "label": "Async-std" }]
                }
            }),
        )
        .await
        .unwrap();
    let fresh_boards: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    let mut kb_app = App::new(fresh_boards);
    term.draw(|f| render(f, &mut kb_app)).unwrap();

    // Clicking the section breadcrumb in the Question container title navigates to Section("Runtime")
    let (sec_rect, sec_target) = kb_app.layout.breadcrumb_links[0].clone();
    assert_eq!(sec_target, ActivePage::Section("Runtime".into()));
    kb_app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: sec_rect.x + 1,
        row: sec_rect.y,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(kb_app.active_page, ActivePage::Section("Runtime".into()));

    kb_app.set_active_page(ActivePage::Question("Q1".into()));
    kb_app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    let kb_act = kb_app
        .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .expect("Enter should toggle & save focused option");
    assert_eq!(kb_app.selected_for("Q1"), &[1]);
    assert!(matches!(
        kb_act,
        TuiAction::Answer { ref answer, .. } if answer == "B. Async-std"
    ));
    execute_action(&client, kb_act).await.unwrap();

    // Drag-and-drop image paste into Discussion attaches base64 PNG and persists via RPC
    let img_path = tmp.path().join("mock-ui.png");
    fs::write(&img_path, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap();
    kb_app.handle_paste(format!("'{}'", img_path.display()));
    assert_eq!(kb_app.current_images().len(), 1);
    assert_eq!(kb_app.current_images()[0].mime_type, "image/png");
    for ch in "check this mockup".chars() {
        kb_app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    let msg_act = kb_app
        .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .expect("Enter should send Discussion message with image");
    assert!(matches!(
        msg_act,
        TuiAction::Steer { ref images, .. } if images.len() == 1 && images[0].mime_type == "image/png"
    ));
    execute_action(&client, msg_act).await.unwrap();

    let boards_img: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    let last_msg = boards_img[0].summary.thread.last().unwrap();
    assert_eq!(last_msg.text, "check this mockup");
    assert_eq!(last_msg.images.len(), 1);
    assert_eq!(last_msg.images[0].mime_type, "image/png");
    assert!(!last_msg.images[0].data_base64.is_empty());

    // Close Discussion window, then open on Summary and test Shift+Enter multiline steer
    kb_app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!kb_app.modal.is_discussion());
    kb_app.set_active_page(ActivePage::Summary);
    kb_app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    for ch in "line 1".chars() {
        kb_app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    kb_app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    for ch in "line 2".chars() {
        kb_app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    assert_eq!(kb_app.composer_height(), 4);
    let steer_act = kb_app
        .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .expect("Enter should submit multiline steer");
    assert!(matches!(
        steer_act,
        TuiAction::Steer { ref text, .. } if text == "line 1\nline 2"
    ));
    execute_action(&client, steer_act).await.unwrap();
    kb_app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    // Action Log checkpoints: verify append-only timeline, revert to #1 (initial), and SendPlan (S)
    let boards_cp: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    let cp_count_before = boards_cp[0].checkpoints.len();
    assert!(
        cp_count_before >= 3,
        "expected initial + action checkpoints"
    );
    assert_eq!(boards_cp[0].checkpoints[0].kind, "initial");
    assert!(boards_cp[0].has_unsent_changes());

    kb_app.apply_boards(boards_cp);
    kb_app.focus = piqado::tui::app::Focus::ActionLog;
    kb_app.selected_checkpoint = 0; // checkpoint #1 (initial pre-edit state)
    assert!(
        kb_app
            .handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE))
            .is_none(),
        "r in ActionLog should open Revert Confirmation modal first"
    );
    assert_eq!(kb_app.modal.revert_seq(), Some(1));
    term.draw(|f| render(f, &mut kb_app)).unwrap();
    assert!(kb_app.layout.revert_modal_area.is_some());
    assert!(kb_app.layout.revert_confirm_button.is_some());

    let revert_act = kb_app
        .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .expect("Enter in Revert Confirmation modal should emit RevertCheckpoint");
    assert_eq!(kb_app.modal.revert_seq(), None);
    assert!(matches!(
        revert_act,
        TuiAction::RevertCheckpoint { seq: 1, .. }
    ));
    execute_action(&client, revert_act).await.unwrap();

    let boards_reverted: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    // Append-only: checkpoint count grew by 1 (`revert` entry appended, nothing deleted)
    assert_eq!(boards_reverted[0].checkpoints.len(), cp_count_before + 1);
    assert_eq!(
        boards_reverted[0].checkpoints.last().unwrap().kind,
        "revert"
    );
    // Board state restored to checkpoint #1 (thread cleared)
    assert!(boards_reverted[0].questions[0].thread.is_empty());

    // Consciously send updated plan to active session via `S`
    kb_app.apply_boards(boards_reverted);
    let send_act = kb_app
        .handle_key(KeyEvent::new(KeyCode::Char('S'), KeyModifiers::NONE))
        .expect("S should emit SendPlan");
    assert!(matches!(send_act, TuiAction::SendPlan { .. }));
    execute_action(&client, send_act).await.unwrap();

    let boards_sent: Vec<BoardRecord> = serde_json::from_value(
        client
            .rpc("board.list", serde_json::json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(boards_sent[0].checkpoints.last().unwrap().kind, "send_plan");
    assert!(!boards_sent[0].has_unsent_changes());

    let _ = shutdown.send(());
    handle.abort();
}

#[test]
fn v2_delta_patching_task_switching_and_readonly_mutation_guard() {
    use piqado::domain::{
        DomainEvent, EventEnvelope, Project, Session, SessionStatus, Task, TodoStatus,
        UpsertProjectInput,
    };

    let project = Project::new(UpsertProjectInput {
        id: "proj-1".into(),
        name: "piqado".into(),
        repo_root: Some("/tmp/piqado".into()),
    })
    .unwrap();
    let session = Session::new("sess-1", "proj-1", Some("live-agent".into())).unwrap();
    let task1 = Task::new("task-1", "proj-1", "Task One").unwrap();

    let mut app = App::new(vec![]);
    app.apply_v2_snapshot(Some(project), Some(session), Some(task1), vec![], 10);

    // 1. TodoUpserted & TodoDeleted patch App state directly without board.list refetches
    let upsert_env = EventEnvelope::new(
        11,
        "proj-1",
        None,
        Some("task-1".into()),
        DomainEvent::TodoUpserted {
            project_id: "proj-1".into(),
            task_id: "task-1".into(),
            todo_id: "td-live".into(),
            title: "Wire SSE deltas".into(),
            status: "in_progress".into(),
            steered_by_user: false,
            plan: None,
        },
    );
    app.apply_v2_delta(&upsert_env);
    assert_eq!(app.v2.todos.len(), 1);
    assert_eq!(app.v2.todos[0].subject, "Wire SSE deltas");
    assert_eq!(app.v2.todos[0].status, TodoStatus::InProgress);

    let done_env = EventEnvelope::new(
        12,
        "proj-1",
        None,
        Some("task-1".into()),
        DomainEvent::TodoUpserted {
            project_id: "proj-1".into(),
            task_id: "task-1".into(),
            todo_id: "td-live".into(),
            title: "Wire SSE deltas".into(),
            status: "completed".into(),
            steered_by_user: false,
            plan: None,
        },
    );
    app.apply_v2_delta(&done_env);
    assert_eq!(app.v2.todos[0].status, TodoStatus::Completed);

    let del_env = EventEnvelope::new(
        13,
        "proj-1",
        None,
        Some("task-1".into()),
        DomainEvent::TodoDeleted {
            project_id: "proj-1".into(),
            task_id: "task-1".into(),
            todo_id: "td-live".into(),
        },
    );
    app.apply_v2_delta(&del_env);
    assert!(app.v2.todos.is_empty());

    // 2. SessionActiveTaskChanged for uncached task returns Some(task_id) for single snapshot fetch
    let switch_env = EventEnvelope::new(
        14,
        "proj-1",
        Some("sess-1".into()),
        Some("task-uncached".into()),
        DomainEvent::SessionActiveTaskChanged {
            project_id: "proj-1".into(),
            session_id: "sess-1".into(),
            task_id: Some("task-uncached".into()),
        },
    );
    assert_eq!(
        app.apply_v2_delta(&switch_env),
        Some("task-uncached".to_string())
    );

    // 3. Transitioning to ReadOnly blocks mutating actions while preserving navigation and quit
    let ro_env = EventEnvelope::new(
        15,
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
    assert!(app.is_readonly());

    // Mutating keys are blocked
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('S'), KeyModifiers::NONE)),
        None
    );
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE)),
        None
    );
    assert!(!app.modal.is_discussion());

    // Navigation (`t` to Todos) and Quit (`q`) still work in read-only mode
    app.handle_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
    assert_eq!(app.active_page, ActivePage::Todos);
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
        Some(TuiAction::Quit)
    );
}
