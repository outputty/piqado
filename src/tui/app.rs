use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::board::{Question, QuestionStatus};
use crate::store::BoardRecord;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivePage {
    Summary,
    Section(String),
    Question(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarItem {
    Summary,
    Section(String),
    Question { code: String, depth: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerMode {
    Ask,
    Answer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    Answer {
        workspace_dir: PathBuf,
        code: String,
        answer: String,
        notes: Option<String>,
    },
    Withdraw {
        workspace_dir: PathBuf,
        code: String,
    },
    Steer {
        workspace_dir: PathBuf,
        text: String,
    },
    AskAgent {
        workspace_dir: PathBuf,
        code: String,
        text: String,
    },
    AskSection {
        workspace_dir: PathBuf,
        section: String,
        text: String,
    },
    PickChoice {
        workspace_dir: PathBuf,
        code: String,
        index: usize,
        picks: Vec<String>,
    },
    ArchiveBoard {
        workspace_dir: PathBuf,
    },
    ToggleHideAnswered {
        workspace_dir: PathBuf,
        hide: bool,
    },
    Quit,
}

#[derive(Debug, Clone, Default)]
pub struct LayoutAreas {
    pub sidebar_area: Rect,
    pub main_area: Rect,
    pub workspace_tabs: Vec<(Rect, usize)>,
    pub hide_answered_rect: Option<Rect>,
    pub archive_rect: Option<Rect>,
    pub sidebar_items: Vec<(Rect, SidebarItem)>,
    pub option_rows: Vec<(Rect, usize)>,
    pub answer_button: Option<Rect>,
    pub undo_button: Option<Rect>,
    pub round_headers: Vec<(Rect, String)>,
    pub choice_buttons: Vec<(Rect, usize, String)>,
    pub composer_area: Option<Rect>,
}

pub struct App {
    pub boards: Vec<BoardRecord>,
    pub active_workspace_idx: usize,
    pub active_page: ActivePage,
    pub sidebar_collapsed: Option<bool>,
    pub hide_answered: bool,
    pub show_raw_mermaid: bool,
    pub composer_mode: ComposerMode,
    pub composer_focused: bool,
    pub selected_options: HashMap<String, Vec<usize>>,
    pub drafts: HashMap<String, String>,
    pub folded_rounds: HashSet<String>,
    pub scroll_offset: u16,
    pub status_message: Option<String>,
    pub layout: LayoutAreas,
}

impl App {
    pub fn new(boards: Vec<BoardRecord>) -> Self {
        let hide_answered = boards.first().map(|b| b.hide_answered).unwrap_or(false);
        let active_page = boards
            .first()
            .and_then(|b| {
                b.questions
                    .first()
                    .map(|q| ActivePage::Question(q.code.clone()))
            })
            .unwrap_or(ActivePage::Summary);
        Self {
            boards,
            active_workspace_idx: 0,
            active_page,
            sidebar_collapsed: None,
            hide_answered,
            show_raw_mermaid: false,
            composer_mode: ComposerMode::Ask,
            composer_focused: false,
            selected_options: HashMap::new(),
            drafts: HashMap::new(),
            folded_rounds: HashSet::new(),
            scroll_offset: 0,
            status_message: None,
            layout: LayoutAreas::default(),
        }
    }

    /// Updates boards from SSE without losing per-page composer drafts, selections, or active page.
    pub fn apply_boards(&mut self, boards: Vec<BoardRecord>) {
        let prev_key = self.current_board().map(|b| b.workspace_key.clone());
        self.boards = boards;
        if let Some(key) = prev_key {
            if let Some(idx) = self.boards.iter().position(|b| b.workspace_key == key) {
                self.active_workspace_idx = idx;
            } else {
                self.active_workspace_idx = 0;
            }
        }
        if let Some(b) = self.current_board() {
            self.hide_answered = b.hide_answered;
        }
    }

    pub fn current_board(&self) -> Option<&BoardRecord> {
        self.boards.get(self.active_workspace_idx)
    }

    pub fn is_sidebar_collapsed(&self, width: u16) -> bool {
        self.sidebar_collapsed.unwrap_or(width < 80)
    }

    pub fn page_key(&self) -> String {
        let ws = self
            .current_board()
            .map(|b| b.workspace_key.as_str())
            .unwrap_or("none");
        let page = match &self.active_page {
            ActivePage::Summary => "summary".to_string(),
            ActivePage::Section(s) => format!("section:{s}"),
            ActivePage::Question(c) => format!("question:{c}"),
        };
        format!("{ws}:{page}")
    }

    pub fn current_draft(&self) -> &str {
        self.drafts
            .get(&self.page_key())
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn current_draft_mut(&mut self) -> &mut String {
        let key = self.page_key();
        self.drafts.entry(key).or_default()
    }

    pub fn visible_sidebar_items(&self) -> Vec<SidebarItem> {
        let mut items = vec![SidebarItem::Summary];
        let Some(record) = self.current_board() else {
            return items;
        };
        let board = record.to_board();
        for sec in board.section_names() {
            items.push(SidebarItem::Section(sec.clone()));
            for row in board.questions_in(&sec) {
                if self.hide_answered && row.question.status != QuestionStatus::Open {
                    continue;
                }
                items.push(SidebarItem::Question {
                    code: row.question.code.clone(),
                    depth: row.depth,
                });
            }
        }
        items
    }

    pub fn selected_for(&self, code: &str) -> &[usize] {
        self.selected_options
            .get(code)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns the letter of an already-selected option that excludes `idx`, if any.
    pub fn excluded_by(&self, q: &Question, idx: usize) -> Option<char> {
        let letter = char::from(b'A' + (idx as u8)).to_string();
        let selected = self.selected_for(&q.code);
        for group in &q.exclusive {
            if group.contains(&letter) {
                for &sel_idx in selected {
                    if sel_idx != idx {
                        let sel_letter = char::from(b'A' + (sel_idx as u8));
                        if group.contains(&sel_letter.to_string()) {
                            return Some(sel_letter);
                        }
                    }
                }
            }
        }
        None
    }

    pub fn toggle_option(&mut self, q: &Question, idx: usize) {
        if idx >= q.options.len() {
            return;
        }
        if self.excluded_by(q, idx).is_some() {
            return;
        }
        let entry = self.selected_options.entry(q.code.clone()).or_default();
        if q.multiple {
            if let Some(pos) = entry.iter().position(|&x| x == idx) {
                entry.remove(pos);
            } else {
                entry.push(idx);
                entry.sort_unstable();
            }
        } else if entry.as_slice() == [idx] {
            entry.clear();
        } else {
            *entry = vec![idx];
        }
    }

    pub fn build_answer_action(&mut self) -> Option<TuiAction> {
        let record = self.current_board()?.clone();
        let ActivePage::Question(ref code) = self.active_page else {
            return None;
        };
        let board = record.to_board();
        let _q = board.get(code).ok()?;
        let picks = self.selected_for(code).to_vec();
        let draft = self.current_draft().trim().to_string();

        let (answer, notes) = if !picks.is_empty() {
            let ans = board.choice_answer(code, &picks).ok()?;
            let n = if draft.is_empty() { None } else { Some(draft) };
            (ans, n)
        } else if !draft.is_empty() {
            (draft, None)
        } else {
            return None;
        };

        self.drafts.remove(&self.page_key());
        self.selected_options.remove(code);

        Some(TuiAction::Answer {
            workspace_dir: PathBuf::from(&record.workspace_dir),
            code: code.clone(),
            answer,
            notes,
        })
    }

    pub fn submit_composer(&mut self) -> Option<TuiAction> {
        if self.composer_mode == ComposerMode::Answer {
            return self.build_answer_action();
        }
        let text = self.current_draft().trim().to_string();
        if text.is_empty() {
            return None;
        }
        let record = self.current_board()?.clone();
        let ws = PathBuf::from(&record.workspace_dir);
        self.drafts.remove(&self.page_key());

        match &self.active_page {
            ActivePage::Summary => Some(TuiAction::Steer {
                workspace_dir: ws,
                text,
            }),
            ActivePage::Section(sec) => Some(TuiAction::AskSection {
                workspace_dir: ws,
                section: sec.clone(),
                text,
            }),
            ActivePage::Question(code) => Some(TuiAction::AskAgent {
                workspace_dir: ws,
                code: code.clone(),
                text,
            }),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(TuiAction::Quit);
        }

        if self.composer_focused {
            match key.code {
                KeyCode::Esc => {
                    self.composer_focused = false;
                }
                KeyCode::Enter => {
                    return self.submit_composer();
                }
                KeyCode::Backspace => {
                    self.current_draft_mut().pop();
                }
                KeyCode::Char(c) => {
                    self.current_draft_mut().push(c);
                }
                _ => {}
            }
            return None;
        }

        match key.code {
            KeyCode::Char('q') => return Some(TuiAction::Quit),
            KeyCode::Char('m') => {
                self.show_raw_mermaid = !self.show_raw_mermaid;
            }
            KeyCode::Char('b') | KeyCode::Char('[') => {
                let next = !self.is_sidebar_collapsed(100);
                self.sidebar_collapsed = Some(next);
            }
            KeyCode::Char('h') => {
                self.hide_answered = !self.hide_answered;
                if let Some(b) = self.current_board() {
                    return Some(TuiAction::ToggleHideAnswered {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                        hide: self.hide_answered,
                    });
                }
            }
            KeyCode::Char('w') => {
                if !self.boards.is_empty() {
                    self.active_workspace_idx = (self.active_workspace_idx + 1) % self.boards.len();
                    self.active_page = ActivePage::Summary;
                    self.scroll_offset = 0;
                }
            }
            KeyCode::Char('i') | KeyCode::Char('/') => {
                self.composer_focused = true;
            }
            KeyCode::Char('u') => {
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board(), &self.active_page)
                {
                    return Some(TuiAction::Withdraw {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                        code: code.clone(),
                    });
                }
            }
            KeyCode::Char('a') | KeyCode::Enter => {
                return self.build_answer_action();
            }
            KeyCode::Char('A') => {
                if let Some(b) = self.current_board() {
                    return Some(TuiAction::ArchiveBoard {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                    });
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_sidebar(1);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_sidebar(-1);
            }
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                let idx = (c as usize) - ('1' as usize);
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board().cloned(), self.active_page.clone())
                {
                    let board = b.to_board();
                    if let Ok(q) = board.get(&code) {
                        self.toggle_option(q, idx);
                    }
                }
            }
            _ => {}
        }
        None
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Option<TuiAction> {
        let MouseEventKind::Down(MouseButton::Left) = mouse.kind else {
            return None;
        };
        let x = mouse.column;
        let y = mouse.row;
        let hit = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;

        for &(rect, ws_idx) in &self.layout.workspace_tabs {
            if hit(rect) {
                self.active_workspace_idx = ws_idx;
                self.active_page = ActivePage::Summary;
                self.scroll_offset = 0;
                return None;
            }
        }

        if let Some(rect) = self.layout.hide_answered_rect {
            if hit(rect) {
                self.hide_answered = !self.hide_answered;
                if let Some(b) = self.current_board() {
                    return Some(TuiAction::ToggleHideAnswered {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                        hide: self.hide_answered,
                    });
                }
            }
        }

        if let Some(rect) = self.layout.archive_rect {
            if hit(rect) {
                if let Some(b) = self.current_board() {
                    return Some(TuiAction::ArchiveBoard {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                    });
                }
            }
        }

        for (rect, item) in &self.layout.sidebar_items {
            if hit(*rect) {
                self.active_page = match item {
                    SidebarItem::Summary => ActivePage::Summary,
                    SidebarItem::Section(s) => ActivePage::Section(s.clone()),
                    SidebarItem::Question { code, .. } => ActivePage::Question(code.clone()),
                };
                self.scroll_offset = 0;
                return None;
            }
        }

        for &(rect, opt_idx) in &self.layout.option_rows {
            if hit(rect) {
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board().cloned(), self.active_page.clone())
                {
                    let board = b.to_board();
                    if let Ok(q) = board.get(&code) {
                        self.toggle_option(q, opt_idx);
                    }
                }
                return None;
            }
        }

        if let Some(rect) = self.layout.answer_button {
            if hit(rect) {
                return self.build_answer_action();
            }
        }

        if let Some(rect) = self.layout.undo_button {
            if hit(rect) {
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board(), &self.active_page)
                {
                    return Some(TuiAction::Withdraw {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                        code: code.clone(),
                    });
                }
            }
        }

        for (rect, round_key) in &self.layout.round_headers {
            if hit(*rect) {
                if !self.folded_rounds.remove(round_key) {
                    self.folded_rounds.insert(round_key.clone());
                }
                return None;
            }
        }

        for (rect, msg_idx, choice) in &self.layout.choice_buttons {
            if hit(*rect) {
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board(), &self.active_page)
                {
                    return Some(TuiAction::PickChoice {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                        code: code.clone(),
                        index: *msg_idx,
                        picks: vec![choice.clone()],
                    });
                }
            }
        }

        if let Some(rect) = self.layout.composer_area {
            if hit(rect) {
                self.composer_focused = true;
            }
        }

        None
    }

    fn move_sidebar(&mut self, delta: isize) {
        let items = self.visible_sidebar_items();
        if items.is_empty() {
            return;
        }
        let cur_idx = items
            .iter()
            .position(|it| match (it, &self.active_page) {
                (SidebarItem::Summary, ActivePage::Summary) => true,
                (SidebarItem::Section(a), ActivePage::Section(b)) => a == b,
                (SidebarItem::Question { code: a, .. }, ActivePage::Question(b)) => a == b,
                _ => false,
            })
            .unwrap_or(0);
        let next_idx = (cur_idx as isize + delta).rem_euclid(items.len() as isize) as usize;
        self.active_page = match &items[next_idx] {
            SidebarItem::Summary => ActivePage::Summary,
            SidebarItem::Section(s) => ActivePage::Section(s.clone()),
            SidebarItem::Question { code, .. } => ActivePage::Question(code.clone()),
        };
        self.scroll_offset = 0;
    }
}
