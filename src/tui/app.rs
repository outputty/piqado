use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use tui_textarea::TextArea;

use crate::board::{ImageAttachment, Question, QuestionStatus};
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
pub enum ComposeTarget {
    Ask,
    Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    Sidebar,
    Question,
    #[default]
    Answers,
    Discussion,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum InputMode {
    #[default]
    Browse,
    Compose(ComposeTarget),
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
        images: Vec<ImageAttachment>,
    },
    AskAgent {
        workspace_dir: PathBuf,
        code: String,
        text: String,
        images: Vec<ImageAttachment>,
    },
    AskSection {
        workspace_dir: PathBuf,
        section: String,
        text: String,
        images: Vec<ImageAttachment>,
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
    pub question_area: Option<Rect>,
    pub answers_area: Option<Rect>,
    pub discussion_area: Option<Rect>,
    pub workspace_tabs: Vec<(Rect, usize)>,
    pub hide_answered_rect: Option<Rect>,
    pub archive_rect: Option<Rect>,
    pub sidebar_items: Vec<(Rect, SidebarItem)>,
    pub breadcrumb_links: Vec<(Rect, ActivePage)>,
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
    pub focus: Focus,
    pub zoomed: bool,
    pub focused_option: usize,
    pub mode: InputMode,
    pub sidebar_collapsed: Option<bool>,
    pub hide_answered: bool,
    pub show_raw_mermaid: bool,
    pub selected_options: HashMap<String, Vec<usize>>,
    pub drafts: HashMap<String, TextArea<'static>>,
    pub pending_images: HashMap<String, Vec<ImageAttachment>>,
    pub expanded_options: HashSet<(String, usize)>,
    pub folded_rounds: HashSet<String>,
    pub scroll_offset: u16,
    pub scroll_max: u16,
    pub answers_scroll: u16,
    pub answers_scroll_max: u16,
    pub discussion_scroll: u16,
    pub discussion_scroll_max: u16,
    pub sidebar_scroll: u16,
    pub sidebar_scroll_max: u16,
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
            focus: Focus::Answers,
            zoomed: false,
            focused_option: 0,
            mode: InputMode::Browse,
            sidebar_collapsed: None,
            hide_answered,
            show_raw_mermaid: false,
            selected_options: HashMap::new(),
            drafts: HashMap::new(),
            pending_images: HashMap::new(),
            expanded_options: HashSet::new(),
            folded_rounds: HashSet::new(),
            scroll_offset: 0,
            scroll_max: 0,
            answers_scroll: 0,
            answers_scroll_max: 0,
            discussion_scroll: 0,
            discussion_scroll_max: 0,
            sidebar_scroll: 0,
            sidebar_scroll_max: 0,
            status_message: None,
            layout: LayoutAreas::default(),
        }
    }

    pub fn is_composing(&self) -> bool {
        matches!(self.mode, InputMode::Compose(_))
    }

    pub fn enter_compose(&mut self, target: ComposeTarget) {
        let valid_target = match (&self.active_page, target) {
            (ActivePage::Question(_), ComposeTarget::Answer) => ComposeTarget::Answer,
            _ => ComposeTarget::Ask,
        };
        self.mode = InputMode::Compose(valid_target);
    }

    pub fn set_active_page(&mut self, page: ActivePage) {
        if matches!(page, ActivePage::Question(_)) {
            if self.focus == Focus::Question {
                self.focus = Focus::Answers;
            }
        } else {
            if matches!(self.mode, InputMode::Compose(ComposeTarget::Answer)) {
                self.mode = InputMode::Browse;
            }
            if self.focus == Focus::Answers {
                self.focus = Focus::Question;
            }
        }
        self.active_page = page;
        self.focused_option = 0;
        self.scroll_offset = 0;
        self.scroll_max = 0;
        self.answers_scroll = 0;
        self.answers_scroll_max = 0;
        self.discussion_scroll = 0;
        self.discussion_scroll_max = 0;
    }

    pub fn is_option_expanded(&self, code: &str, idx: usize) -> bool {
        self.expanded_options.contains(&(code.to_string(), idx))
    }

    pub fn toggle_option_details(&mut self, code: &str, idx: usize) {
        let key = (code.to_string(), idx);
        if !self.expanded_options.remove(&key) {
            self.expanded_options.insert(key);
        }
    }

    /// Scrolls whichever panel currently has focus (works for Sidebar, Question, Answers, Discussion).
    pub fn scroll_active_panel(&mut self, delta: isize) {
        let (off, max) = match self.focus {
            Focus::Sidebar => (&mut self.sidebar_scroll, self.sidebar_scroll_max),
            Focus::Question => (&mut self.scroll_offset, self.scroll_max),
            Focus::Answers => (&mut self.answers_scroll, self.answers_scroll_max),
            Focus::Discussion => (&mut self.discussion_scroll, self.discussion_scroll_max),
        };
        *off = (*off as isize + delta).clamp(0, max as isize) as u16;
    }

    pub fn has_discussion(&self) -> bool {
        let Some(record) = self.current_board() else {
            return false;
        };
        let board = record.to_board();
        match &self.active_page {
            ActivePage::Summary => !board.summary_rounds().is_empty(),
            ActivePage::Section(sec) => !board.section_rounds(sec).unwrap_or_default().is_empty(),
            ActivePage::Question(code) => !board.rounds_of(code).unwrap_or_default().is_empty(),
        }
    }

    pub fn active_panels(&self) -> Vec<Focus> {
        let mut panels = Vec::new();
        if !self.is_sidebar_collapsed(self.layout.sidebar_area.width.max(100)) {
            panels.push(Focus::Sidebar);
        }
        panels.push(Focus::Question);
        if matches!(self.active_page, ActivePage::Question(_)) {
            panels.push(Focus::Answers);
        }
        panels.push(Focus::Discussion);
        panels
    }

    pub fn current_images(&self) -> &[ImageAttachment] {
        self.pending_images
            .get(&self.page_key())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Parses a terminal drag-and-drop / bracketed paste payload.
    /// Image file paths are attached as base64 `ImageAttachment`s; plain text is inserted into the input.
    pub fn handle_paste(&mut self, text: String) {
        let mut attached = 0usize;
        for candidate in parse_dropped_paths(&text) {
            if let Some(img) = ImageAttachment::from_path(&candidate) {
                let key = self.page_key();
                self.pending_images.entry(key).or_default().push(img);
                attached += 1;
            }
        }
        if attached > 0 {
            self.focus = Focus::Discussion;
            self.enter_compose(ComposeTarget::Ask);
            self.status_message = Some(format!("Attached {attached} image(s)"));
        } else {
            self.focus = Focus::Discussion;
            self.enter_compose(ComposeTarget::Ask);
            self.current_textarea_mut().insert_str(&text);
        }
    }

    pub fn rotate_focus(&mut self, delta: isize) {
        let panels = self.active_panels();
        if panels.is_empty() {
            return;
        }
        let cur = panels.iter().position(|&p| p == self.focus).unwrap_or(0);
        let next = (cur as isize + delta).rem_euclid(panels.len() as isize) as usize;
        self.focus = panels[next];
    }

    pub fn scroll_discussion_by(&mut self, delta: isize) {
        let next =
            (self.discussion_scroll as isize + delta).clamp(0, self.discussion_scroll_max as isize);
        self.discussion_scroll = next as u16;
    }

    fn current_question_option_count(&self) -> usize {
        let (Some(b), ActivePage::Question(code)) = (self.current_board(), &self.active_page)
        else {
            return 0;
        };
        b.to_board().get(code).map(|q| q.options.len()).unwrap_or(0)
    }

    /// Submits currently selected options/draft, or selects & submits `focused_option` directly.
    pub fn answer_or_submit_focused(&mut self) -> Option<TuiAction> {
        if let (Some(b), ActivePage::Question(code)) =
            (self.current_board().cloned(), self.active_page.clone())
        {
            let has_picks = !self.selected_for(&code).is_empty();
            let has_draft = !self.current_draft().trim().is_empty();
            if !has_picks && !has_draft {
                let board = b.to_board();
                if let Ok(q) = board.get(&code) {
                    if self.focused_option < q.options.len() {
                        self.toggle_option(q, self.focused_option);
                    }
                }
            }
        }
        self.build_answer_action()
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let next = (self.scroll_offset as isize + delta).clamp(0, self.scroll_max as isize);
        self.scroll_offset = next as u16;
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

    pub fn current_draft(&self) -> String {
        self.drafts
            .get(&self.page_key())
            .map(|ta| ta.lines().join("\n"))
            .unwrap_or_default()
    }

    pub fn current_textarea_mut(&mut self) -> &mut TextArea<'static> {
        let key = self.page_key();
        self.drafts.entry(key).or_default()
    }

    /// Dynamic height (including borders) for the multiline discussion/steering input box.
    pub fn composer_height(&self) -> u16 {
        let lines = self
            .drafts
            .get(&self.page_key())
            .map(|ta| ta.lines().len() as u16)
            .unwrap_or(1);
        (lines + 2).clamp(3, 7)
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
        if matches!(self.mode, InputMode::Compose(ComposeTarget::Answer)) {
            return self.build_answer_action();
        }
        let mut text = self.current_draft().trim().to_string();
        let key = self.page_key();
        let mut images = self.pending_images.remove(&key).unwrap_or_default();

        // Fallback for terminals without bracketed paste: if the entire input is an image path, attach it.
        if images.is_empty() && !text.is_empty() {
            let paths = parse_dropped_paths(&text);
            if !paths.is_empty() && paths.iter().all(|p| p.exists()) {
                let mut parsed = Vec::new();
                for p in &paths {
                    if let Some(img) = ImageAttachment::from_path(p) {
                        parsed.push(img);
                    }
                }
                if !parsed.is_empty() {
                    images = parsed;
                    text.clear();
                }
            }
        }

        if text.is_empty() && images.is_empty() {
            return None;
        }
        let record = self.current_board()?.clone();
        let ws = PathBuf::from(&record.workspace_dir);
        self.drafts.remove(&key);

        match &self.active_page {
            ActivePage::Summary => Some(TuiAction::Steer {
                workspace_dir: ws,
                text,
                images,
            }),
            ActivePage::Section(sec) => Some(TuiAction::AskSection {
                workspace_dir: ws,
                section: sec.clone(),
                text,
                images,
            }),
            ActivePage::Question(code) => Some(TuiAction::AskAgent {
                workspace_dir: ws,
                code: code.clone(),
                text,
                images,
            }),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(TuiAction::Quit);
        }

        match &self.mode {
            InputMode::Compose(_) => match key.code {
                KeyCode::Esc => {
                    self.mode = InputMode::Browse;
                    None
                }
                KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    let key = self.page_key();
                    self.pending_images.remove(&key);
                    None
                }
                KeyCode::Enter
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        || key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    self.current_textarea_mut().insert_newline();
                    None
                }
                KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.current_textarea_mut().insert_newline();
                    None
                }
                KeyCode::Enter => {
                    let action = self.submit_composer();
                    self.mode = InputMode::Browse;
                    action
                }
                _ => {
                    self.current_textarea_mut().input(key);
                    None
                }
            },
            InputMode::Browse => self.handle_browse_key(key),
        }
    }

    fn handle_browse_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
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
                    self.set_active_page(ActivePage::Summary);
                }
            }
            KeyCode::Char('i') | KeyCode::Char('/') => {
                self.focus = Focus::Discussion;
                self.enter_compose(ComposeTarget::Ask);
            }
            KeyCode::Char('n') => {
                self.enter_compose(ComposeTarget::Answer);
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_active_panel(-8);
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
            KeyCode::Tab => {
                self.rotate_focus(1);
            }
            KeyCode::BackTab => {
                self.rotate_focus(-1);
            }
            KeyCode::Char('z') => {
                self.zoomed = !self.zoomed;
            }
            KeyCode::Esc => {
                if self.zoomed {
                    self.zoomed = false;
                }
            }
            KeyCode::Left => {
                self.rotate_focus(-1);
            }
            KeyCode::Right => {
                self.rotate_focus(1);
            }
            KeyCode::Char(' ') => {
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board().cloned(), self.active_page.clone())
                {
                    let board = b.to_board();
                    if let Ok(q) = board.get(&code) {
                        self.toggle_option(q, self.focused_option);
                    }
                }
            }
            KeyCode::Char('a') => {
                return self.answer_or_submit_focused();
            }
            KeyCode::Enter => match self.focus {
                Focus::Sidebar => {
                    self.focus = if matches!(self.active_page, ActivePage::Question(_)) {
                        Focus::Answers
                    } else {
                        Focus::Question
                    };
                }
                Focus::Answers | Focus::Question => {
                    return self.answer_or_submit_focused();
                }
                Focus::Discussion => {
                    self.enter_compose(ComposeTarget::Ask);
                }
            },
            KeyCode::Char('A') => {
                if let Some(b) = self.current_board() {
                    return Some(TuiAction::ArchiveBoard {
                        workspace_dir: PathBuf::from(&b.workspace_dir),
                    });
                }
            }
            KeyCode::Char('e') => {
                if let ActivePage::Question(code) = self.active_page.clone() {
                    self.toggle_option_details(&code, self.focused_option);
                }
            }
            KeyCode::PageDown => self.scroll_active_panel(8),
            KeyCode::PageUp => self.scroll_active_panel(-8),
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_active_panel(8);
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.scroll_active_panel(2);
            }
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.scroll_active_panel(-2);
            }
            KeyCode::Down | KeyCode::Char('j') => match self.focus {
                Focus::Sidebar => self.move_sidebar(1),
                Focus::Answers => {
                    let count = self.current_question_option_count();
                    if count > 0 {
                        self.focused_option = (self.focused_option + 1) % count;
                    }
                }
                Focus::Discussion => self.scroll_discussion_by(1),
                Focus::Question => self.scroll_by(1),
            },
            KeyCode::Up | KeyCode::Char('k') => match self.focus {
                Focus::Sidebar => self.move_sidebar(-1),
                Focus::Answers => {
                    let count = self.current_question_option_count();
                    if count > 0 {
                        self.focused_option = (self.focused_option + count - 1) % count;
                    }
                }
                Focus::Discussion => self.scroll_discussion_by(-1),
                Focus::Question => self.scroll_by(-1),
            },
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                let idx = (c as usize) - ('1' as usize);
                if let (Some(b), ActivePage::Question(code)) =
                    (self.current_board().cloned(), self.active_page.clone())
                {
                    let board = b.to_board();
                    if let Ok(q) = board.get(&code) {
                        if idx < q.options.len() {
                            self.focused_option = idx;
                            self.toggle_option(q, idx);
                        }
                    }
                }
            }
            _ => {}
        }
        None
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Option<TuiAction> {
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                self.scroll_active_panel(3);
                return None;
            }
            MouseEventKind::ScrollUp => {
                self.scroll_active_panel(-3);
                return None;
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            _ => return None,
        }
        let x = mouse.column;
        let y = mouse.row;
        let hit = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;

        for &(rect, ws_idx) in &self.layout.workspace_tabs {
            if hit(rect) {
                self.active_workspace_idx = ws_idx;
                self.set_active_page(ActivePage::Summary);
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
                let page = match item {
                    SidebarItem::Summary => ActivePage::Summary,
                    SidebarItem::Section(s) => ActivePage::Section(s.clone()),
                    SidebarItem::Question { code, .. } => ActivePage::Question(code.clone()),
                };
                self.set_active_page(page);
                return None;
            }
        }

        for (rect, page) in &self.layout.breadcrumb_links {
            if hit(*rect) {
                self.focus = Focus::Question;
                self.set_active_page(page.clone());
                return None;
            }
        }

        for &(rect, opt_idx) in &self.layout.option_rows {
            if hit(rect) {
                self.focus = Focus::Answers;
                self.focused_option = opt_idx;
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
                self.enter_compose(ComposeTarget::Ask);
                return None;
            }
        }

        if let Some(rect) = self.layout.discussion_area {
            if hit(rect) {
                self.focus = Focus::Discussion;
                return None;
            }
        }
        if let Some(rect) = self.layout.answers_area {
            if hit(rect) {
                self.focus = Focus::Answers;
                return None;
            }
        }
        if let Some(rect) = self.layout.question_area {
            if hit(rect) {
                self.focus = Focus::Question;
                return None;
            }
        }
        if hit(self.layout.sidebar_area) {
            self.focus = Focus::Sidebar;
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
        let next_page = match &items[next_idx] {
            SidebarItem::Summary => ActivePage::Summary,
            SidebarItem::Section(s) => ActivePage::Section(s.clone()),
            SidebarItem::Question { code, .. } => ActivePage::Question(code.clone()),
        };
        self.set_active_page(next_page);
    }
}

/// Parses shell-escaped, quoted, or `file://` path(s) dropped into a terminal.
fn parse_dropped_paths(raw: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let unquoted = trimmed
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(trimmed);
        let cleaned = unquoted
            .strip_prefix("file://")
            .unwrap_or(unquoted)
            .replace("\\ ", " ")
            .replace("%20", " ");
        let p = PathBuf::from(&cleaned);
        if p.exists() {
            out.push(p);
        }
    }
    out
}
