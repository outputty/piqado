use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::board::{Question, QuestionBoard, Section, Summary};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("could not determine OS local data directory")]
    NoDataDir,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("random generation error: {0}")]
    Random(String),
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
            board_id: random_hex(8)?,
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

    /// Loads the active board for `workspace_dir` (canonicalizing symlinks), or creates a fresh
    /// in-memory record without touching `workspace_dir`.
    pub fn load_or_create(&self, workspace_dir: &Path) -> Result<BoardRecord, StoreError> {
        let (canonical, key) = workspace_key(workspace_dir)?;
        let path = self.board_path(&key);
        if path.exists() {
            let content = fs::read_to_string(&path)?;
            let record: BoardRecord = serde_json::from_str(&content)?;
            Ok(record)
        } else {
            BoardRecord::fresh(&canonical, key)
        }
    }

    /// Atomically writes `record` to `<data_dir>/boards/<workspace_key>/current.json` via `.tmp` + rename.
    pub fn save(&self, record: &BoardRecord) -> Result<PathBuf, StoreError> {
        let path = self.board_path(&record.workspace_key);
        write_json_atomic(&path, record)?;
        Ok(path)
    }

    /// Archives the current board (if any) under `archive/` and starts a fresh active board
    /// for the same workspace.
    pub fn archive_board(&self, workspace_dir: &Path) -> Result<BoardRecord, StoreError> {
        let (canonical, key) = workspace_key(workspace_dir)?;
        let current_path = self.board_path(&key);
        if current_path.exists() {
            let content = fs::read_to_string(&current_path)?;
            let mut old: BoardRecord = serde_json::from_str(&content)?;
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

    /// Lists all active boards across workspaces, most recently updated first.
    pub fn list_boards(&self) -> Result<Vec<BoardRecord>, StoreError> {
        let boards_dir = self.boards_dir();
        if !boards_dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&boards_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let current = entry.path().join("current.json");
            if current.exists() {
                let content = fs::read_to_string(&current)?;
                let record: BoardRecord = serde_json::from_str(&content)?;
                out.push(record);
            }
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(out)
    }

    /// Lists archived boards for `workspace_dir`, most recently archived first.
    pub fn list_archives(&self, workspace_dir: &Path) -> Result<Vec<BoardRecord>, StoreError> {
        let (_, key) = workspace_key(workspace_dir)?;
        let dir = self.archive_dir(&key);
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                let content = fs::read_to_string(&path)?;
                let record: BoardRecord = serde_json::from_str(&content)?;
                out.push(record);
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
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let hash_prefix = hex_encode(&digest[..6]);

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

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');

    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
    }

    fs::rename(&tmp_path, path)?;
    Ok(())
}

pub fn random_hex(num_bytes: usize) -> Result<String, StoreError> {
    let mut buf = vec![0u8; num_bytes];
    getrandom::getrandom(&mut buf).map_err(|e| StoreError::Random(e.to_string()))?;
    Ok(hex_encode(&buf))
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
