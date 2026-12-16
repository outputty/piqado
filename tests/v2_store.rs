use std::fs;
use std::path::Path;

use piqado::adapters::storage::{MemoryStore, SqliteStore};
use piqado::domain::question::{AnswerBy, AskInput, QuestionOption, QuestionStatus};
use piqado::domain::{
    DomainError, Project, Session, SessionStatus, Task, TaskStatus, UpsertProjectInput,
};
use piqado::ports::Storage;
use tempfile::tempdir;

fn run_storage_conformance_suite(store: &dyn Storage) {
    // 1. Project upsert, get, list, update
    let p1 = Project::new(UpsertProjectInput {
        id: "piqado".to_string(),
        name: "Piqado".to_string(),
        repo_root: Some("/tmp/piqado".to_string()),
    })
    .unwrap();
    let saved_p1 = store.upsert_project(p1).unwrap();
    assert_eq!(saved_p1.id, "piqado");
    assert_eq!(saved_p1.name, "Piqado");

    let fetched_p1 = store.get_project("piqado").unwrap().unwrap();
    assert_eq!(fetched_p1.repo_root.as_deref(), Some("/tmp/piqado"));
    assert!(store.get_project("missing").unwrap().is_none());

    let p2 = Project::new(UpsertProjectInput {
        id: "laygo".to_string(),
        name: "Laygo".to_string(),
        repo_root: None,
    })
    .unwrap();
    store.upsert_project(p2).unwrap();
    assert_eq!(store.list_projects().unwrap().len(), 2);

    // 2. Session upsert requires existing project
    let orphan_session = Session::new("sess-orphan", "no-such-project", None).unwrap();
    assert!(matches!(
        store.upsert_session(orphan_session),
        Err(DomainError::NotFound {
            entity: "project",
            ..
        })
    ));

    let mut s1 = Session::new("sess-1", "piqado", Some("main build".to_string())).unwrap();
    store.upsert_session(s1.clone()).unwrap();
    let fetched_s1 = store.get_session("sess-1").unwrap().unwrap();
    assert_eq!(fetched_s1.status, SessionStatus::Live);
    assert_eq!(fetched_s1.name.as_deref(), Some("main build"));

    s1.mark_readonly();
    store.upsert_session(s1).unwrap();
    let updated_s1 = store.get_session("sess-1").unwrap().unwrap();
    assert_eq!(updated_s1.status, SessionStatus::ReadOnly);
    assert_eq!(store.list_sessions_by_project("piqado").unwrap().len(), 1);
    assert_eq!(store.list_sessions_by_project("laygo").unwrap().len(), 0);

    // 3. Task upsert + embedded Q&A board + checkpoints
    let mut task = Task::new("T-42", "piqado", "Onion core").unwrap();
    let mut board = task.to_board();
    board
        .ask(AskInput {
            question: "Which storage adapter?".to_string(),
            description: Some("Pick default".to_string()),
            example: None,
            section: Some("Architecture".to_string()),
            preamble: None,
            parent: None,
            multiple: false,
            blocking: false,
            exclusive: vec![],
            waits_for: None,
            options: vec![
                QuestionOption {
                    label: "SQLite".to_string(),
                    detail: Some("WAL mode".to_string()),
                    context: None,
                },
                QuestionOption {
                    label: "Memory".to_string(),
                    detail: Some("Tests only".to_string()),
                    context: None,
                },
            ],
        })
        .unwrap();
    board.finalize("Q1", "A", None, AnswerBy::User).unwrap();
    task.apply_board(&board);
    task.status = TaskStatus::Active;

    store.upsert_task(task.clone()).unwrap();

    let fetched_task = store.get_task("T-42").unwrap().unwrap();
    assert_eq!(fetched_task.title, "Onion core");
    assert_eq!(fetched_task.questions.len(), 1);
    assert_eq!(fetched_task.questions[0].status, QuestionStatus::Final);
    assert_eq!(
        fetched_task.questions[0].answer.as_deref(),
        Some("A. SQLite")
    );

    let cp1 = store
        .append_checkpoint(
            "T-42",
            "send_plan",
            "Sent Q1",
            Some(fetched_task.snapshot()),
        )
        .unwrap();
    let cp2 = store
        .append_checkpoint("T-42", "steer", "Adjusted plan", None)
        .unwrap();
    assert_eq!(cp1.seq, 1);
    assert_eq!(cp2.seq, 2);

    let checkpoints = store.list_checkpoints("T-42").unwrap();
    assert_eq!(checkpoints.len(), 2);
    assert!(checkpoints[0].snapshot.is_some());
    assert!(checkpoints[1].snapshot.is_none());

    let listed = store.list_tasks_by_project("piqado").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].checkpoints.len(), 2);

    assert!(matches!(
        store.append_checkpoint("no-such-task", "send_plan", "nope", None),
        Err(DomainError::NotFound { entity: "task", .. })
    ));
}

#[test]
fn memory_store_passes_storage_conformance_suite() {
    let store = MemoryStore::new();
    run_storage_conformance_suite(&store);
}

#[test]
fn sqlite_store_passes_storage_conformance_suite() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("piqado-v2.db");
    let store = SqliteStore::open(&db_path).unwrap();
    run_storage_conformance_suite(&store);
}

#[test]
fn sqlite_store_persists_across_reopen() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("persist.db");

    {
        let store = SqliteStore::open(&db_path).unwrap();
        let project = Project::new(UpsertProjectInput {
            id: "proj-1".to_string(),
            name: "Project One".to_string(),
            repo_root: None,
        })
        .unwrap();
        store.upsert_project(project).unwrap();

        let task = Task::new("T-1", "proj-1", "First task").unwrap();
        store.upsert_task(task).unwrap();
        store
            .append_checkpoint("T-1", "send_plan", "Initial checkpoint", None)
            .unwrap();
    }

    let reopened = SqliteStore::open(&db_path).unwrap();
    let proj = reopened.get_project("proj-1").unwrap().unwrap();
    assert_eq!(proj.name, "Project One");

    let task = reopened.get_task("T-1").unwrap().unwrap();
    assert_eq!(task.title, "First task");
    assert_eq!(task.checkpoints.len(), 1);
    assert_eq!(task.checkpoints[0].summary, "Initial checkpoint");
}

#[test]
fn domain_and_ports_have_zero_framework_dependencies() {
    let forbidden = ["diesel", "axum", "rmcp", "reqwest", "ratatui"];
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    for rel in ["src/domain", "src/ports"] {
        let dir = manifest_dir.join(rel);
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let content = fs::read_to_string(&path).unwrap();
            for crate_name in forbidden {
                let forbidden_use = format!("use {crate_name}");
                let forbidden_path = format!("{crate_name}::");
                assert!(
                    !content.contains(&forbidden_use) && !content.contains(&forbidden_path),
                    "Onion Architecture violation: {} references forbidden crate '{}'",
                    path.display(),
                    crate_name
                );
            }
        }
    }
}
