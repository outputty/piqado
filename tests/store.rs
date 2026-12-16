use std::fs;

use piqado::board::{AskInput, QuestionBoard};
use piqado::store::{default_data_dir, workspace_key, BoardStore};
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

    // Ask a question and save via real workspace
    let mut record = store.load_or_create(&workspace).unwrap();
    let mut board = QuestionBoard::new();
    board
        .ask(AskInput {
            question: "Store test?".into(),
            ..Default::default()
        })
        .unwrap();
    record.apply_board(&board);
    let saved_path = store.save(&record).unwrap();

    assert!(saved_path.starts_with(data_dir.join("boards")));
    assert!(!saved_path.with_extension("json.tmp").exists());

    // Loading via symlink returns the same board
    let loaded = store.load_or_create(&link).unwrap();
    assert_eq!(loaded.board_id, record.board_id);
    assert_eq!(loaded.questions.len(), 1);
    assert_eq!(loaded.questions[0].question, "Store test?");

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

    let store = BoardStore::new(None).unwrap();
    assert_eq!(store.boards_dir(), expected.join("boards"));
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

    // Current board on disk is the fresh one
    let current = store.load_or_create(&workspace).unwrap();
    assert_eq!(current.board_id, fresh.board_id);
    assert!(current.questions.is_empty());

    // Archive contains the old board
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
