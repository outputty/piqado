use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;
use uuid::Uuid;

use crate::board::{Question, QuestionBoard, QuestionStatus, Section, Summary};
use crate::schema::{boards, questions, sections};

pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("could not determine OS local data directory")]
    NoDataDir,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("SQLite connection error: {0}")]
    Connection(#[from] diesel::ConnectionError),

    #[error("SQLite query error: {0}")]
    Diesel(#[from] diesel::result::Error),

    #[error("SQLite migration error: {0}")]
    Migration(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardRecord {
    pub board_id: String,
    pub workspace_dir: String,
    pub workspace_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub summary: Summary,
    #[serde(default)]
    pub hide_answered: bool,
}

impl BoardRecord {
    pub fn fresh(workspace_dir: &Path, workspace_key: String) -> Result<Self, StoreError> {
        Ok(Self {
            board_id: Uuid::new_v4().simple().to_string(),
            workspace_dir: workspace_dir.to_string_lossy().into_owned(),
            workspace_key,
            session_id: None,
            updated_at: Utc::now().to_rfc3339(),
            archived_at: None,
            questions: Vec::new(),
            sections: Vec::new(),
            summary: Summary::default(),
            hide_answered: false,
        })
    }

    pub fn to_board(&self) -> QuestionBoard {
        QuestionBoard::from_snapshot(
            self.questions.clone(),
            self.sections.clone(),
            self.summary.clone(),
        )
    }

    pub fn apply_board(&mut self, board: &QuestionBoard) {
        self.questions = board.snapshot();
        self.sections = board.section_snapshot();
        self.summary = board.summary_snapshot();
        self.updated_at = Utc::now().to_rfc3339();
    }
}

#[derive(Debug, Clone, Identifiable, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = boards, primary_key(board_id), treat_none_as_null = true)]
struct BoardRow {
    board_id: String,
    workspace_key: String,
    workspace_dir: String,
    session_id: Option<String>,
    hide_answered: i32,
    summary_json: String,
    updated_at: String,
    archived_at: Option<String>,
}

#[derive(Debug, Clone, Identifiable, Queryable, Selectable, Insertable, Associations)]
#[diesel(table_name = sections, primary_key(board_id, name), belongs_to(BoardRow, foreign_key = board_id))]
struct SectionRow {
    board_id: String,
    position: i32,
    name: String,
    preamble: Option<String>,
    messages_json: String,
}

#[derive(Debug, Clone, Identifiable, Queryable, Selectable, Insertable, Associations)]
#[diesel(table_name = questions, primary_key(board_id, code), belongs_to(BoardRow, foreign_key = board_id))]
struct QuestionRow {
    board_id: String,
    position: i32,
    code: String,
    parent_code: Option<String>,
    section_name: Option<String>,
    status: String,
    question: String,
    payload_json: String,
}

#[derive(Clone)]
pub struct BoardStore {
    data_dir: PathBuf,
    conn: Arc<Mutex<SqliteConnection>>,
}

impl std::fmt::Debug for BoardStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoardStore")
            .field("db_path", &self.db_path())
            .finish()
    }
}

impl BoardStore {
    pub fn new(data_dir: Option<PathBuf>) -> Result<Self, StoreError> {
        let dir = match data_dir {
            Some(d) => d,
            None => default_data_dir()?,
        };
        let db_path = dir.join("piqado.db");
        let mut conn = open_and_migrate(&db_path)?;
        import_legacy_json_boards(&mut conn, &dir)?;
        Ok(Self {
            data_dir: dir,
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("piqado.db")
    }

    pub fn load_or_create(&self, workspace_dir: &Path) -> Result<BoardRecord, StoreError> {
        let (canonical, key) = workspace_key(workspace_dir)?;
        let mut conn = self.conn.lock().expect("sqlite connection mutex poisoned");
        let row: Option<BoardRow> = boards::table
            .filter(boards::workspace_key.eq(&key))
            .filter(boards::archived_at.is_null())
            .select(BoardRow::as_select())
            .first(&mut *conn)
            .optional()?;

        match row {
            Some(board_row) => {
                let mut records = hydrate_records(&mut conn, vec![board_row])?;
                Ok(records.remove(0))
            }
            None => BoardRecord::fresh(&canonical, key),
        }
    }

    pub fn save(&self, record: &BoardRecord) -> Result<PathBuf, StoreError> {
        let mut conn = self.conn.lock().expect("sqlite connection mutex poisoned");
        upsert_record(&mut conn, record)?;
        Ok(self.db_path())
    }

    pub fn archive_board(&self, workspace_dir: &Path) -> Result<BoardRecord, StoreError> {
        let (canonical, key) = workspace_key(workspace_dir)?;
        let fresh = BoardRecord::fresh(&canonical, key.clone())?;
        let now = Utc::now().to_rfc3339();

        let mut conn = self.conn.lock().expect("sqlite connection mutex poisoned");
        conn.transaction::<_, StoreError, _>(|conn| {
            diesel::update(
                boards::table
                    .filter(boards::workspace_key.eq(&key))
                    .filter(boards::archived_at.is_null()),
            )
            .set(boards::archived_at.eq(Some(&now)))
            .execute(conn)?;

            upsert_record_in_tx(conn, &fresh)?;
            Ok(())
        })?;

        Ok(fresh)
    }

    pub fn list_boards(&self) -> Result<Vec<BoardRecord>, StoreError> {
        let mut conn = self.conn.lock().expect("sqlite connection mutex poisoned");
        let rows: Vec<BoardRow> = boards::table
            .filter(boards::archived_at.is_null())
            .order(boards::updated_at.desc())
            .select(BoardRow::as_select())
            .load(&mut *conn)?;
        hydrate_records(&mut conn, rows)
    }

    pub fn list_archives(&self, workspace_dir: &Path) -> Result<Vec<BoardRecord>, StoreError> {
        let (_, key) = workspace_key(workspace_dir)?;
        let mut conn = self.conn.lock().expect("sqlite connection mutex poisoned");
        let rows: Vec<BoardRow> = boards::table
            .filter(boards::workspace_key.eq(&key))
            .filter(boards::archived_at.is_not_null())
            .order(boards::archived_at.desc())
            .select(BoardRow::as_select())
            .load(&mut *conn)?;
        hydrate_records(&mut conn, rows)
    }
}

/// Opens SQLite in WAL mode with foreign keys enabled and runs all pending embedded migrations.
pub fn open_and_migrate(db_path: &Path) -> Result<SqliteConnection, StoreError> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut conn = SqliteConnection::establish(&db_path.to_string_lossy())?;
    conn.batch_execute(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )?;
    conn.run_pending_migrations(MIGRATIONS)
        .map_err(|e| StoreError::Migration(e.to_string()))?;
    Ok(conn)
}

fn status_str(status: &QuestionStatus) -> &'static str {
    match status {
        QuestionStatus::Open => "open",
        QuestionStatus::Final => "final",
        QuestionStatus::Dropped => "dropped",
    }
}

fn upsert_record(conn: &mut SqliteConnection, record: &BoardRecord) -> Result<(), StoreError> {
    conn.transaction(|conn| upsert_record_in_tx(conn, record))
}

fn upsert_record_in_tx(
    conn: &mut SqliteConnection,
    record: &BoardRecord,
) -> Result<(), StoreError> {
    let board_row = BoardRow {
        board_id: record.board_id.clone(),
        workspace_key: record.workspace_key.clone(),
        workspace_dir: record.workspace_dir.clone(),
        session_id: record.session_id.clone(),
        hide_answered: i32::from(record.hide_answered),
        summary_json: serde_json::to_string(&record.summary)?,
        updated_at: record.updated_at.clone(),
        archived_at: record.archived_at.clone(),
    };

    diesel::insert_into(boards::table)
        .values(&board_row)
        .on_conflict(boards::board_id)
        .do_update()
        .set(&board_row)
        .execute(conn)?;

    diesel::delete(sections::table.filter(sections::board_id.eq(&record.board_id)))
        .execute(conn)?;
    for (idx, sec) in record.sections.iter().enumerate() {
        let row = SectionRow {
            board_id: record.board_id.clone(),
            position: idx as i32,
            name: sec.name.clone(),
            preamble: sec.preamble.clone(),
            messages_json: serde_json::to_string(&sec.thread)?,
        };
        diesel::insert_into(sections::table)
            .values(&row)
            .execute(conn)?;
    }

    diesel::delete(questions::table.filter(questions::board_id.eq(&record.board_id)))
        .execute(conn)?;
    for (idx, q) in record.questions.iter().enumerate() {
        let row = QuestionRow {
            board_id: record.board_id.clone(),
            position: idx as i32,
            code: q.code.clone(),
            parent_code: q.parent.clone(),
            section_name: q.section.clone(),
            status: status_str(&q.status).to_string(),
            question: q.question.clone(),
            payload_json: serde_json::to_string(q)?,
        };
        diesel::insert_into(questions::table)
            .values(&row)
            .execute(conn)?;
    }

    Ok(())
}

/// Hydrates `BoardRecord`s with their sections and questions in 2 batched Diesel `BelongingTo` queries.
fn hydrate_records(
    conn: &mut SqliteConnection,
    board_rows: Vec<BoardRow>,
) -> Result<Vec<BoardRecord>, StoreError> {
    if board_rows.is_empty() {
        return Ok(Vec::new());
    }

    let section_rows: Vec<SectionRow> = SectionRow::belonging_to(&board_rows)
        .order(sections::position.asc())
        .select(SectionRow::as_select())
        .load(conn)?;
    let grouped_sections = section_rows.grouped_by(&board_rows);

    let question_rows: Vec<QuestionRow> = QuestionRow::belonging_to(&board_rows)
        .order(questions::position.asc())
        .select(QuestionRow::as_select())
        .load(conn)?;
    let grouped_questions = question_rows.grouped_by(&board_rows);

    let mut out = Vec::with_capacity(board_rows.len());
    for ((b, secs), qs) in board_rows
        .into_iter()
        .zip(grouped_sections)
        .zip(grouped_questions)
    {
        let sections = secs
            .into_iter()
            .map(|s| {
                Ok(Section {
                    name: s.name,
                    preamble: s.preamble,
                    thread: serde_json::from_str(&s.messages_json)?,
                })
            })
            .collect::<Result<Vec<_>, StoreError>>()?;

        let questions = qs
            .into_iter()
            .map(|q| Ok(serde_json::from_str(&q.payload_json)?))
            .collect::<Result<Vec<_>, StoreError>>()?;

        out.push(BoardRecord {
            board_id: b.board_id,
            workspace_dir: b.workspace_dir,
            workspace_key: b.workspace_key,
            session_id: b.session_id,
            updated_at: b.updated_at,
            archived_at: b.archived_at,
            questions,
            sections,
            summary: serde_json::from_str(&b.summary_json)?,
            hide_answered: b.hide_answered != 0,
        });
    }

    Ok(out)
}

/// One-time idempotent import of legacy `<data_dir>/boards/*/current.json` and `archive/*.json` files.
fn import_legacy_json_boards(
    conn: &mut SqliteConnection,
    data_dir: &Path,
) -> Result<(), StoreError> {
    let legacy_dir = data_dir.join("boards");
    if !legacy_dir.exists() {
        return Ok(());
    }

    let mut legacy_records = Vec::new();
    for entry in fs::read_dir(&legacy_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let current = entry.path().join("current.json");
        if current.exists() {
            if let Ok(rec) = serde_json::from_str::<BoardRecord>(&fs::read_to_string(&current)?) {
                legacy_records.push(rec);
            }
        }
        let archive = entry.path().join("archive");
        if archive.exists() {
            for a_entry in fs::read_dir(&archive)? {
                let path = a_entry?.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Ok(rec) =
                        serde_json::from_str::<BoardRecord>(&fs::read_to_string(&path)?)
                    {
                        legacy_records.push(rec);
                    }
                }
            }
        }
    }

    if legacy_records.is_empty() {
        return Ok(());
    }

    conn.transaction::<_, StoreError, _>(|conn| {
        for rec in &legacy_records {
            let exists: Option<String> = boards::table
                .filter(boards::board_id.eq(&rec.board_id))
                .select(boards::board_id)
                .first(conn)
                .optional()?;
            if exists.is_none() {
                upsert_record_in_tx(conn, rec)?;
            }
        }
        Ok(())
    })
}

pub fn default_data_dir() -> Result<PathBuf, StoreError> {
    dirs::data_local_dir()
        .map(|d| d.join("piqado"))
        .ok_or(StoreError::NoDataDir)
}

/// Canonicalizes `workspace_dir` (`realpath`) and returns `(canonical_path, "<slug>-<sha256_prefix>")`.
pub fn workspace_key(workspace_dir: &Path) -> Result<(PathBuf, String), StoreError> {
    let canonical = fs::canonicalize(workspace_dir)?;
    let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
    let hash_prefix = hex::encode(&digest[..6]);

    let base = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workspace");
    let slug: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "workspace" } else { slug };

    Ok((canonical, format!("{slug}-{hash_prefix}")))
}

/// Atomically writes JSON to `path` via `tempfile::NamedTempFile::persist` (used for `daemon.json`).
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    tmp.write_all(json.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
