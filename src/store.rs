use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;
use uuid::Uuid;

use crate::board::{Question, QuestionBoard, Section, Summary};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("could not determine OS local data directory")]
    NoDataDir,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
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

#[derive(Debug, Clone)]
pub struct BoardStore {
    data_dir: PathBuf,
}

impl BoardStore {
    pub fn new(data_dir: Option<PathBuf>) -> Result<Self, StoreError> {
        let dir = match data_dir {
            Some(d) => d,
            None => default_data_dir()?,
        };
        Ok(Self { data_dir: dir })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn boards_dir(&self) -> PathBuf {
        self.data_dir.join("boards")
    }

    pub fn board_dir(&self, key: &str) -> PathBuf {
        self.boards_dir().join(key)
    }

    pub fn board_path(&self, key: &str) -> PathBuf {
        self.board_dir(key).join("current.json")
    }

    pub fn archive_dir(&self, key: &str) -> PathBuf {
        self.board_dir(key).join("archive")
    }

    pub fn load_or_create(&self, workspace_dir: &Path) -> Result<BoardRecord, StoreError> {
        let (canonical, key) = workspace_key(workspace_dir)?;
        let path = self.board_path(&key);
        if path.exists() {
            Ok(serde_json::from_str(&fs::read_to_string(&path)?)?)
        } else {
            BoardRecord::fresh(&canonical, key)
        }
    }

    pub fn save(&self, record: &BoardRecord) -> Result<PathBuf, StoreError> {
        let path = self.board_path(&record.workspace_key);
        write_json_atomic(&path, record)?;
        Ok(path)
    }

    pub fn archive_board(&self, workspace_dir: &Path) -> Result<BoardRecord, StoreError> {
        let (canonical, key) = workspace_key(workspace_dir)?;
        let current_path = self.board_path(&key);
        if current_path.exists() {
            let mut old: BoardRecord = serde_json::from_str(&fs::read_to_string(&current_path)?)?;
            let now = Utc::now();
            old.archived_at = Some(now.to_rfc3339());
            let ts_slug = now.format("%Y%m%dT%H%M%SZ");
            let archive_path = self
                .archive_dir(&key)
                .join(format!("{ts_slug}-{}.json", old.board_id));
            write_json_atomic(&archive_path, &old)?;
        }
        let fresh = BoardRecord::fresh(&canonical, key)?;
        self.save(&fresh)?;
        Ok(fresh)
    }

    pub fn list_boards(&self) -> Result<Vec<BoardRecord>, StoreError> {
        let boards_dir = self.boards_dir();
        if !boards_dir.exists() {
            return Ok(Vec::new());
        }
        let mut out: Vec<BoardRecord> = Vec::new();
        for entry in fs::read_dir(&boards_dir)? {
            let entry = entry?;
            let current = entry.path().join("current.json");
            if entry.file_type()?.is_dir() && current.exists() {
                out.push(serde_json::from_str(&fs::read_to_string(&current)?)?);
            }
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(out)
    }

    pub fn list_archives(&self, workspace_dir: &Path) -> Result<Vec<BoardRecord>, StoreError> {
        let (_, key) = workspace_key(workspace_dir)?;
        let dir = self.archive_dir(&key);
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out: Vec<BoardRecord> = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                out.push(serde_json::from_str(&fs::read_to_string(&path)?)?);
            }
        }
        out.sort_by(|a, b| b.archived_at.cmp(&a.archived_at));
        Ok(out)
    }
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

/// Atomically writes JSON to `path` via `tempfile::NamedTempFile::persist`.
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
