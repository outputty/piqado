use std::fs;

use diesel_migrations::MigrationHarness;
use piqado::board::{AskInput, QuestionBoard};
use piqado::store::{
    default_data_dir, open_and_migrate, workspace_key, write_json_atomic, BoardRecord, BoardStore,
    MIGRATIONS,
};
use tempfile::TempDir;

#[test]
fn canonicalizes_symlinked_workspace_and_writes_zero_files_inside_workspace() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("real-workspace");
    fs::create_dir_all(&workspace).unwrap();

    #[cfg(unix)]
    let link = {
        let l = tmp.path().join("symlink-workspace");
        std::os::unix::fs::symlink(&workspace, &l).unwrap();
        l
    };
    #[cfg(not(unix))]
    let link = workspace.clone();

    let store = BoardStore::new(Some(data_dir.clone())).unwrap();
    let (real_canon, key1) = workspace_key(&workspace).unwrap();
    let (link_canon, key2) = workspace_key(&link).unwrap();
    assert_eq!(real_canon, link_canon);
    assert_eq!(key1, key2);

    // Ask a parent + child question and save via real workspace
    let mut record = store.load_or_create(&workspace).unwrap();
    let mut board = QuestionBoard::new();
    board
        .ask(AskInput {
            section: Some("Storage".into()),
            preamble: Some("SQLite backend".into()),
            question: "Store test?".into(),
            ..Default::default()
        })
        .unwrap();
    board
        .ask(AskInput {
            parent: Some("Q1".into()),
            question: "Child follow-up?".into(),
            ..Default::default()
        })
        .unwrap();
    record.apply_board(&board);
    let saved_path = store.save(&record).unwrap();

    assert_eq!(saved_path, data_dir.join("piqado.db"));
    assert!(saved_path.exists());

    // Loading via symlink returns the same board with parent-child order intact
    let loaded = store.load_or_create(&link).unwrap();
    assert_eq!(loaded.board_id, record.board_id);
    assert_eq!(loaded.sections.len(), 1);
    assert_eq!(loaded.questions.len(), 2);
    assert_eq!(loaded.questions[0].code, "Q1");
    assert_eq!(loaded.questions[1].code, "Q1a");
    assert_eq!(loaded.questions[1].parent.as_deref(), Some("Q1"));

    // Zero files created inside workspace
    let entries: Vec<_> = fs::read_dir(&workspace).unwrap().collect();
    assert!(
        entries.is_empty(),
        "workspace directory must remain untouched"
    );
}

#[test]
fn default_data_dir_uses_os_local_data_dir_piqado() {
    let default_dir = default_data_dir().unwrap();
    let expected = dirs::data_local_dir().unwrap().join("piqado");
    assert_eq!(default_dir, expected);

    let tmp = TempDir::new().unwrap();
    let store = BoardStore::new(Some(tmp.path().to_path_buf())).unwrap();
    assert_eq!(store.db_path(), tmp.path().join("piqado.db"));
}

#[test]
fn archive_board_starts_fresh_board_and_preserves_archive() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("proj");
    fs::create_dir_all(&workspace).unwrap();

    let store = BoardStore::new(Some(data_dir)).unwrap();
    let mut first = store.load_or_create(&workspace).unwrap();
    let first_id = first.board_id.clone();

    let mut board = first.to_board();
    board
        .ask(AskInput {
            question: "First round?".into(),
            ..Default::default()
        })
        .unwrap();
    first.apply_board(&board);
    store.save(&first).unwrap();

    let fresh = store.archive_board(&workspace).unwrap();
    assert_ne!(fresh.board_id, first_id);
    assert!(fresh.questions.is_empty());
    assert!(fresh.archived_at.is_none());

    // Current board in SQLite is the fresh one
    let current = store.load_or_create(&workspace).unwrap();
    assert_eq!(current.board_id, fresh.board_id);
    assert!(current.questions.is_empty());

    // Archive contains the old board with its questions intact
    let archives = store.list_archives(&workspace).unwrap();
    assert_eq!(archives.len(), 1);
    assert_eq!(archives[0].board_id, first_id);
    assert_eq!(archives[0].questions.len(), 1);
    assert!(archives[0].archived_at.is_some());

    // list_boards sees 1 active board
    let all = store.list_boards().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].board_id, fresh.board_id);
}

#[test]
fn diesel_migrations_are_reversible_and_reapplicable() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("piqado.db");
    let mut conn = open_and_migrate(&db_path).unwrap();

    let reverted_len = conn.revert_all_migrations(MIGRATIONS).unwrap().len();
    assert!(reverted_len > 0);

    let reapplied_len = conn.run_pending_migrations(MIGRATIONS).unwrap().len();
    assert_eq!(reapplied_len, reverted_len);
}

#[test]
fn imports_legacy_json_boards_idempotently() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("legacy-ws");
    fs::create_dir_all(&workspace).unwrap();

    let (canonical, key) = workspace_key(&workspace).unwrap();
    let mut current = BoardRecord::fresh(&canonical, key.clone()).unwrap();
    let mut board = QuestionBoard::new();
    board
        .ask(AskInput {
            question: "Legacy active?".into(),
            ..Default::default()
        })
        .unwrap();
    current.apply_board(&board);

    let mut archived = BoardRecord::fresh(&canonical, key.clone()).unwrap();
    archived.archived_at = Some("2026-01-01T00:00:00Z".into());

    let legacy_dir = data_dir.join("boards").join(&key);
    write_json_atomic(&legacy_dir.join("current.json"), &current).unwrap();
    write_json_atomic(&legacy_dir.join("archive").join("old.json"), &archived).unwrap();

    // First open imports both active and archived legacy JSON boards
    let store1 = BoardStore::new(Some(data_dir.clone())).unwrap();
    let loaded = store1.load_or_create(&workspace).unwrap();
    assert_eq!(loaded.board_id, current.board_id);
    assert_eq!(loaded.questions.len(), 1);
    assert_eq!(loaded.questions[0].question, "Legacy active?");

    let archives = store1.list_archives(&workspace).unwrap();
    assert_eq!(archives.len(), 1);
    assert_eq!(archives[0].board_id, archived.board_id);

    // Second open is idempotent (no duplicate or unique-index errors)
    let store2 = BoardStore::new(Some(data_dir)).unwrap();
    assert_eq!(store2.list_boards().unwrap().len(), 1);
    assert_eq!(store2.list_archives(&workspace).unwrap().len(), 1);
}
