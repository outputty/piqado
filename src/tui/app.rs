use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use tui_textarea::TextArea;

use crate::board::{ImageAttachment, Question, QuestionStatus};
use crate::domain::{
    DomainEvent, EventEnvelope, Project, Session, SessionStatus, Task, TodoItem, TodoKind,
    TodoStatus, UpsertProjectInput,
};
use crate::store::BoardRecord;
use crate::tui::components::modals::{
    ActiveModal, AnswersModalState, DiscussionState, ProjectPickerState, RevertModalState,
};
use crate::tui::components::ui::ScrollState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivePage {
    Summary,
    Todos,
    Section(String),
    Question(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarItem {
    Summary,
    Todos,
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
    Project,
    Worktrees,
    Sidebar,
    Question,
    #[default]
    Answers,
    ActionLog,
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
    PickDiscussionChoice {
        workspace_dir: PathBuf,
        index: usize,
        choice: String,
    },
    ArchiveBoard {
        workspace_dir: PathBuf,
    },
    ToggleHideAnswered {
        workspace_dir: PathBuf,
        hide: bool,
    },
    RevertCheckpoint {
        workspace_dir: PathBuf,
        seq: i32,
    },
    SendPlan {
        workspace_dir: PathBuf,
    },
    UpdateTodo {
        todo_id: String,
        status: Option<crate::domain::TodoStatus>,
        plan: Option<String>,
        steered_by_user: Option<bool>,
    },
    SwitchV2Session {
        project_id: String,
        session_id: String,
    },
    CopyText(String),
    OpenUrl(String),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub start: (u16, u16),
    pub end: (u16, u16),
    pub bounds: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub board_idx: usize,
    pub workspace_key: String,
    pub name: String,
    pub open_count: usize,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectGroup {
    pub name: String,
    pub open_count: usize,
    pub updated_at: String,
    pub workspaces: Vec<WorkspaceEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    Sidebar,
    MainVsLogHorizontal,
    MainVsLogVertical,
    QuestionVsAnswers,
}

#[derive(Debug, Clone, Default)]
pub struct LayoutAreas {
    pub body_area: Rect,
    pub sidebar_area: Rect,
    pub main_area: Rect,
    pub question_page_area: Rect,
    pub question_area: Option<Rect>,
    pub answers_area: Option<Rect>,
    pub action_log_area: Option<Rect>,
    pub discussion_window_area: Option<Rect>,
    pub answers_modal_area: Option<Rect>,
    pub project_picker_area: Option<Rect>,
    pub revert_modal_area: Option<Rect>,
    pub revert_confirm_button: Option<Rect>,
    pub revert_cancel_button: Option<Rect>,
    pub resize_handles: Vec<(Rect, ResizeHandle)>,
    pub project_pill_rect: Option<Rect>,
    pub workspace_tabs: Vec<(Rect, usize)>,
    pub add_worktree_rect: Option<Rect>,
    pub project_picker_rows: Vec<(Rect, String)>,
    pub welcome_area: Option<Rect>,
    pub welcome_rows: Vec<(Rect, usize)>,
    pub send_plan_button: Option<Rect>,
    pub hide_answered_rect: Option<Rect>,
    pub archive_rect: Option<Rect>,
    pub sidebar_items: Vec<(Rect, SidebarItem)>,
    pub breadcrumb_links: Vec<(Rect, ActivePage)>,
    pub url_links: Vec<(Rect, String)>,
    pub option_rows: Vec<(Rect, usize)>,
    pub answers_modal_option_rows: Vec<(Rect, usize)>,
    pub answer_button: Option<Rect>,
    pub undo_button: Option<Rect>,
    pub answer_composer_area: Option<Rect>,
    pub answers_modal_composer_area: Option<Rect>,
    pub checkpoint_rows: Vec<(Rect, i32)>,
    pub revert_button: Option<Rect>,
    pub round_headers: Vec<(Rect, String)>,
    pub choice_buttons: Vec<(Rect, usize, String)>,
    pub composer_area: Option<Rect>,
}

/// Per-workspace UI state isolated by `workspace_key` so worktrees never collide on
/// option selections, folded discussion rounds, or panel scroll positions.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceUiState {
    pub selected_options: HashMap<String, Vec<usize>>,
    pub folded_rounds: HashSet<String>,
    pub page_scroll: ScrollState,
    pub answers_scroll: ScrollState,
    pub answers_follow_focus: bool,
    pub action_log_scroll: ScrollState,
    pub sidebar_scroll: ScrollState,
}

#[derive(Debug, Clone, Default)]
pub struct V2SessionState {
    pub projects: Vec<Project>,
    pub sessions: Vec<Session>,
    pub project: Option<Project>,
    pub session: Option<Session>,
    pub active_task: Option<Task>,
    pub tasks: Vec<Task>,
    pub todos: Vec<TodoItem>,
    pub last_seq: u64,
    pub selected_todo: usize,
    pub collapse_steps: bool,
    pub expanded_todos: HashSet<String>,
    pub todos_scroll: ScrollState,
}

pub struct App {
    pub boards: Vec<BoardRecord>,
    pub v2: V2SessionState,
    pub active_project: Option<String>,
    pub active_workspace_idx: usize,
    pub open_worktrees: HashMap<String, Vec<String>>,
    pub last_project_worktree: HashMap<String, String>,
    pub welcome_selected: usize,
    pub welcome_scroll: ScrollState,
    pub active_page: ActivePage,
    pub focus: Focus,
    pub zoomed: bool,
    pub modal: ActiveModal,
    pub focused_option: usize,
    pub selected_checkpoint: usize,
    pub mode: InputMode,
    pub sidebar_collapsed: Option<bool>,
    pub hide_answered: bool,
    pub show_raw_mermaid: bool,
    pub workspace_ui: HashMap<String, WorkspaceUiState>,
    pub drafts: HashMap<String, TextArea<'static>>,
    pub pending_images: HashMap<String, Vec<ImageAttachment>>,
    pub anim_tick: u8,
    pub drag_anchor: Option<(u16, u16)>,
    pub selection: Option<TextSelection>,
    pub active_resize: Option<ResizeHandle>,
    pub sidebar_width: u16,
    pub main_col_pct: u16,
    pub action_log_height: Option<u16>,
    pub answers_height: Option<u16>,
    pub last_screen: Vec<Vec<char>>,
    pub status_message: Option<String>,
    pub layout: LayoutAreas,
}

impl App {
    pub fn new(boards: Vec<BoardRecord>) -> Self {
        let active_workspace_idx = most_recent_board_idx(&boards);
        let mut active_project: Option<String> = None;
        let mut open_worktrees: HashMap<String, Vec<String>> = HashMap::new();
        let mut last_project_worktree: HashMap<String, String> = HashMap::new();
        if let Some(active) = boards.get(active_workspace_idx) {
            let proj = active.project_name();
            active_project = Some(proj.clone());
            open_worktrees
                .entry(proj.clone())
                .or_default()
                .push(active.workspace_key.clone());
            last_project_worktree.insert(proj, active.workspace_key.clone());
        }
        let hide_answered = boards
            .get(active_workspace_idx)
            .map(|b| b.hide_answered)
            .unwrap_or(false);
        let active_page = boards
            .get(active_workspace_idx)
            .and_then(|b| {
                b.questions
                    .iter()
                    .find(|q| q.status == QuestionStatus::Open)
                    .or_else(|| b.questions.first())
                    .map(|q| ActivePage::Question(q.code.clone()))
            })
            .unwrap_or(ActivePage::Summary);
        let selected_checkpoint = boards
            .get(active_workspace_idx)
            .map(|b| b.checkpoints.len().saturating_sub(1))
            .unwrap_or(0);
        Self {
            boards,
            v2: V2SessionState::default(),
            active_project,
            active_workspace_idx,
            open_worktrees,
            last_project_worktree,
            welcome_selected: 0,
            welcome_scroll: ScrollState::default(),
            active_page,
            focus: Focus::Answers,
            zoomed: false,
            modal: ActiveModal::None,
            focused_option: 0,
            selected_checkpoint,
            mode: InputMode::Browse,
            sidebar_collapsed: None,
            hide_answered,
            show_raw_mermaid: false,
            workspace_ui: HashMap::new(),
            drafts: HashMap::new(),
            pending_images: HashMap::new(),
            anim_tick: 0,
            drag_anchor: None,
            selection: None,
            active_resize: None,
            sidebar_width: 32,
            main_col_pct: 65,
            action_log_height: None,
            answers_height: None,
            last_screen: Vec::new(),
            status_message: None,
            layout: LayoutAreas::default(),
        }
    }

    fn active_workspace_key(&self) -> String {
        self.current_board()
            .map(|b| b.workspace_key.clone())
            .unwrap_or_else(|| "none".to_string())
    }

    fn ws_ui(&self) -> Option<&WorkspaceUiState> {
        let key = self.current_board()?.workspace_key.as_str();
        self.workspace_ui.get(key)
    }

    fn ws_ui_mut(&mut self) -> &mut WorkspaceUiState {
        let key = self.active_workspace_key();
        self.workspace_ui.entry(key).or_default()
    }

    pub fn page_scroll(&self) -> ScrollState {
        self.ws_ui().map(|u| u.page_scroll).unwrap_or_default()
    }

    pub fn set_page_scroll(&mut self, state: ScrollState) {
        self.ws_ui_mut().page_scroll = state;
    }

    pub fn answers_scroll(&self) -> ScrollState {
        self.ws_ui().map(|u| u.answers_scroll).unwrap_or_default()
    }

    pub fn set_answers_scroll(&mut self, state: ScrollState) {
        self.ws_ui_mut().answers_scroll = state;
    }

    pub fn answers_follow_focus(&self) -> bool {
        self.ws_ui().is_some_and(|u| u.answers_follow_focus)
    }

    pub fn set_answers_follow_focus(&mut self, follow: bool) {
        self.ws_ui_mut().answers_follow_focus = follow;
    }

    pub fn action_log_scroll(&self) -> ScrollState {
        self.ws_ui()
            .map(|u| u.action_log_scroll)
            .unwrap_or_default()
    }

    pub fn set_action_log_scroll(&mut self, state: ScrollState) {
        self.ws_ui_mut().action_log_scroll = state;
    }

    pub fn sidebar_scroll(&self) -> ScrollState {
        self.ws_ui().map(|u| u.sidebar_scroll).unwrap_or_default()
    }

    pub fn set_sidebar_scroll(&mut self, state: ScrollState) {
        self.ws_ui_mut().sidebar_scroll = state;
    }

    pub fn is_round_folded(&self, round_key: &str) -> bool {
        self.ws_ui()
            .is_some_and(|u| u.folded_rounds.contains(round_key))
    }

    pub fn toggle_round_folded(&mut self, round_key: &str) {
        let folded = &mut self.ws_ui_mut().folded_rounds;
        if !folded.remove(round_key) {
            folded.insert(round_key.to_string());
        }
    }

    pub fn discussion_choice_idx(&self) -> usize {
        match &self.modal {
            ActiveModal::Discussion(st) => st.choice_idx,
            _ => 0,
        }
    }

    pub fn is_composing(&self) -> bool {
        matches!(self.mode, InputMode::Compose(_))
    }

    pub fn enter_compose(&mut self, target: ComposeTarget) {
        if self.is_readonly() {
            self.status_message = Some("Read-only session (agent disconnected)".into());
            return;
        }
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
        if self.modal.is_answers() {
            self.modal = ActiveModal::None;
        }
        self.focused_option = 0;
        let ui = self.ws_ui_mut();
        ui.page_scroll.reset();
        ui.answers_scroll.reset();
    }

    pub fn open_answers_modal(&mut self) {
        if matches!(self.active_page, ActivePage::Question(_)) {
            self.modal = ActiveModal::Answers(AnswersModalState {
                scroll: ScrollState::default(),
                follow_focus: true,
            });
            self.mode = InputMode::Browse;
        }
    }

    pub fn close_answers_modal(&mut self) {
        if self.modal.is_answers() {
            self.modal = ActiveModal::None;
        }
        self.mode = InputMode::Browse;
    }

    pub fn open_revert_modal(&mut self) {
        if self.is_readonly() {
            self.status_message = Some("Read-only session (agent disconnected)".into());
            return;
        }
        let seq = self
            .current_board()
            .and_then(|b| b.checkpoints.get(self.selected_checkpoint))
            .map(|cp| cp.seq);
        if let Some(seq) = seq {
            self.modal = ActiveModal::Revert(RevertModalState::new(seq));
            self.mode = InputMode::Browse;
        }
    }

    pub fn close_revert_modal(&mut self) {
        if self.modal.revert_seq().is_some() {
            self.modal = ActiveModal::None;
        }
    }

    pub fn scroll_revert_modal_by(&mut self, delta: isize) {
        if let ActiveModal::Revert(st) = &mut self.modal {
            st.scroll.scroll_by(delta);
        }
    }

    pub fn confirm_revert_modal(&mut self) -> Option<TuiAction> {
        let seq = self.modal.revert_seq()?;
        self.modal = ActiveModal::None;
        let b = self.current_board()?;
        Some(TuiAction::RevertCheckpoint {
            workspace_dir: PathBuf::from(&b.workspace_dir),
            seq,
        })
    }

    pub fn open_project_picker(&mut self) {
        let active_proj = self.active_project_name().unwrap_or_default();
        let groups = self.projects();
        let selected = groups
            .iter()
            .position(|g| g.name == active_proj)
            .unwrap_or(0);
        self.modal = ActiveModal::ProjectPicker(ProjectPickerState {
            query: String::new(),
            selected,
            scroll: ScrollState::default(),
        });
        self.mode = InputMode::Browse;
    }

    pub fn close_project_picker(&mut self) {
        if self.modal.is_project_picker() {
            self.modal = ActiveModal::None;
        }
    }

    pub fn scroll_project_picker_by(&mut self, delta: isize) {
        if let ActiveModal::ProjectPicker(st) = &mut self.modal {
            st.scroll.scroll_by(delta);
        }
    }

    /// Groups all boards by project name, with worktrees inside each project and projects
    /// themselves sorted by last activity (`updated_at`) descending (most recently active first).
    pub fn projects(&self) -> Vec<ProjectGroup> {
        let mut by_project: HashMap<String, Vec<WorkspaceEntry>> = HashMap::new();
        for (board_idx, b) in self.boards.iter().enumerate() {
            let (project, ws_name) = b.project_and_workspace();
            let open_count = b
                .questions
                .iter()
                .filter(|q| q.status == QuestionStatus::Open)
                .count();
            by_project.entry(project).or_default().push(WorkspaceEntry {
                board_idx,
                workspace_key: b.workspace_key.clone(),
                name: ws_name,
                open_count,
                updated_at: b.updated_at.clone(),
            });
        }
        let mut groups: Vec<ProjectGroup> = by_project
            .into_iter()
            .map(|(name, mut workspaces)| {
                workspaces.sort_by(|a, b| {
                    compare_activity_asc(&b.updated_at, &a.updated_at)
                        .then_with(|| a.name.cmp(&b.name))
                });
                let open_count = workspaces.iter().map(|w| w.open_count).sum();
                let updated_at = workspaces
                    .first()
                    .map(|w| w.updated_at.clone())
                    .unwrap_or_default();
                ProjectGroup {
                    name,
                    open_count,
                    updated_at,
                    workspaces,
                }
            })
            .collect();
        groups.sort_by(|a, b| {
            compare_activity_asc(&b.updated_at, &a.updated_at).then_with(|| a.name.cmp(&b.name))
        });
        groups
    }

    /// Name of the currently selected project (falling back to the active board's project).
    pub fn active_project_name(&self) -> Option<String> {
        if let Some(ref name) = self.active_project {
            if self.boards.iter().any(|b| b.project_name() == *name) {
                return Some(name.clone());
            }
        }
        self.current_board().map(BoardRecord::project_name)
    }

    /// Returns all worktrees belonging to the active project, sorted by activity descending.
    pub fn active_project_worktrees(&self) -> Vec<WorkspaceEntry> {
        let Some(proj) = self.active_project_name() else {
            return Vec::new();
        };
        self.projects()
            .into_iter()
            .find(|g| g.name == proj)
            .map(|g| g.workspaces)
            .unwrap_or_default()
    }

    /// Returns the currently opened worktree tabs for `project_name`, sorted by activity descending.
    pub fn open_worktrees_for_project(&self, project_name: &str) -> Vec<WorkspaceEntry> {
        let Some(keys) = self.open_worktrees.get(project_name) else {
            return Vec::new();
        };
        self.projects()
            .into_iter()
            .find(|g| g.name == project_name)
            .map(|g| {
                g.workspaces
                    .into_iter()
                    .filter(|w| keys.iter().any(|k| k == &w.workspace_key))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns the currently opened worktree tabs for the active project, sorted by activity descending.
    pub fn open_worktrees_for_active_project(&self) -> Vec<WorkspaceEntry> {
        let Some(proj) = self.active_project_name() else {
            return Vec::new();
        };
        self.open_worktrees_for_project(&proj)
    }

    /// True when the active project has no open worktrees yet, so the Welcome screen is shown.
    pub fn is_welcome_screen(&self) -> bool {
        let Some(proj) = self.active_project_name() else {
            return false;
        };
        self.open_worktrees_for_project(&proj).is_empty()
    }

    /// Switches to `project_name`. If that project already has open worktree tabs, activates the
    /// last active open one; otherwise enters the Welcome screen so the user can choose which
    /// worktree to open.
    pub fn select_project(&mut self, project_name: &str) {
        let groups = self.projects();
        if !groups.iter().any(|g| g.name == project_name) {
            return;
        }
        self.active_project = Some(project_name.to_string());
        let open = self.open_worktrees_for_project(project_name);
        if !open.is_empty() {
            let target_idx = self
                .last_project_worktree
                .get(project_name)
                .and_then(|key| {
                    open.iter()
                        .find(|w| &w.workspace_key == key)
                        .map(|w| w.board_idx)
                })
                .unwrap_or(open[0].board_idx);
            self.select_board(target_idx);
        } else {
            self.modal = ActiveModal::None;
            self.mode = InputMode::Browse;
            self.welcome_selected = 0;
            self.welcome_scroll.reset();
            self.focus = Focus::Question;
        }
    }

    /// Returns the filtered list of `ProjectGroup`s matching the active project picker query.
    pub fn filtered_projects(&self) -> Vec<ProjectGroup> {
        let query = match &self.modal {
            ActiveModal::ProjectPicker(st) => st.query.trim().to_lowercase(),
            _ => String::new(),
        };
        let groups = self.projects();
        if query.is_empty() {
            return groups;
        }
        let q = query;
        groups
            .into_iter()
            .filter(|g| {
                g.name.to_lowercase().contains(&q)
                    || g.workspaces
                        .iter()
                        .any(|w| w.name.to_lowercase().contains(&q))
            })
            .collect()
    }

    /// Opens `board_idx` as a worktree tab in its project (if not already open), makes it active,
    /// and navigates to its first open question (or first question / Summary).
    pub fn select_board(&mut self, board_idx: usize) {
        if board_idx >= self.boards.len() {
            return;
        }
        self.active_workspace_idx = board_idx;
        if let Some(b) = self.boards.get(board_idx) {
            let proj = b.project_name();
            let key = b.workspace_key.clone();
            self.active_project = Some(proj.clone());
            let entry = self.open_worktrees.entry(proj.clone()).or_default();
            if !entry.iter().any(|k| k == &key) {
                entry.push(key.clone());
            }
            self.last_project_worktree.insert(proj, key);
        }
        let next_page = self
            .boards
            .get(board_idx)
            .and_then(|b| {
                b.questions
                    .iter()
                    .find(|q| q.status == QuestionStatus::Open)
                    .or_else(|| b.questions.first())
                    .map(|q| ActivePage::Question(q.code.clone()))
            })
            .unwrap_or(ActivePage::Summary);
        self.hide_answered = self
            .boards
            .get(board_idx)
            .map(|b| b.hide_answered)
            .unwrap_or(false);
        self.selected_checkpoint = self
            .boards
            .get(board_idx)
            .map(|b| b.checkpoints.len().saturating_sub(1))
            .unwrap_or(0);
        self.set_active_page(next_page);
    }

    /// Closes the active worktree tab; if no open worktrees remain in the active project, returns
    /// to that project's Welcome screen.
    pub fn close_active_worktree_tab(&mut self) {
        let Some(proj) = self.active_project_name() else {
            return;
        };
        let Some(active) = self.current_board() else {
            return;
        };
        let key = active.workspace_key.clone();
        if let Some(keys) = self.open_worktrees.get_mut(&proj) {
            keys.retain(|k| k != &key);
        }
        let remaining = self.open_worktrees_for_project(&proj);
        if let Some(first) = remaining.first() {
            self.select_board(first.board_idx);
        } else {
            self.welcome_selected = 0;
            self.welcome_scroll.reset();
            self.focus = Focus::Question;
        }
    }

    /// Opens the next unopened worktree in the active project (or cycles open worktrees).
    pub fn open_next_worktree_in_project(&mut self) {
        let all = self.active_project_worktrees();
        let open = self.open_worktrees_for_active_project();
        if let Some(unopened) = all
            .iter()
            .find(|w| !open.iter().any(|o| o.workspace_key == w.workspace_key))
        {
            self.select_board(unopened.board_idx);
        } else {
            self.shift_workspace_in_project(1);
        }
    }

    /// Cycles open worktrees within the active project (or opens the next worktree if only 1 open).
    pub fn cycle_workspace_in_project(&mut self) {
        let open = self.open_worktrees_for_active_project();
        if open.len() > 1 {
            self.shift_workspace_in_project(1);
        } else {
            self.open_next_worktree_in_project();
        }
    }

    /// Moves forward (`delta > 0`) or backward (`delta < 0`) across the active project's open worktrees.
    pub fn shift_workspace_in_project(&mut self, delta: isize) {
        let worktrees = self.open_worktrees_for_active_project();
        if worktrees.len() <= 1 {
            return;
        }
        let pos = worktrees
            .iter()
            .position(|w| w.board_idx == self.active_workspace_idx)
            .unwrap_or(0) as isize;
        let next = (pos + delta).rem_euclid(worktrees.len() as isize) as usize;
        self.select_board(worktrees[next].board_idx);
    }

    /// Handles a remote focus request (e.g. clicking the `pi-piqado` extension panel in Pi):
    /// updates boards, opens the requested worktree in its project, makes it active, and optionally
    /// focuses a specific question code.
    pub fn focus_workspace(
        &mut self,
        boards: Vec<BoardRecord>,
        workspace_key: &str,
        code: Option<&str>,
    ) {
        self.apply_boards(boards);
        let Some(idx) = self
            .boards
            .iter()
            .position(|b| b.workspace_key == workspace_key)
        else {
            return;
        };
        self.modal = ActiveModal::None;
        self.mode = InputMode::Browse;
        self.select_board(idx);
        if let Some(q_code) = code {
            if let Some(b) = self.current_board() {
                if b.questions.iter().any(|q| q.code == q_code) {
                    self.set_active_page(ActivePage::Question(q_code.to_string()));
                }
            }
        }
        if let Some(b) = self.current_board() {
            self.status_message = Some(format!(
                "Opened {}/{}",
                b.project_name(),
                b.workspace_name()
            ));
        }
    }

    pub fn scroll_answers_modal_by(&mut self, delta: isize) {
        if let ActiveModal::Answers(st) = &mut self.modal {
            st.follow_focus = false;
            st.scroll.scroll_by(delta);
        }
    }

    pub fn scroll_panel_at(&mut self, x: u16, y: u16, delta: isize) {
        if self.modal.scroll_by(delta) {
            return;
        }
        if self.is_welcome_screen() {
            self.welcome_scroll.scroll_by(delta);
            return;
        }
        let hit = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        let target = if self.layout.answers_area.is_some_and(hit) {
            Some(Focus::Answers)
        } else if self.layout.question_area.is_some_and(hit) {
            Some(Focus::Question)
        } else if self.layout.action_log_area.is_some_and(hit) {
            Some(Focus::ActionLog)
        } else if self.layout.sidebar_area.width > 0 && hit(self.layout.sidebar_area) {
            Some(Focus::Sidebar)
        } else {
            None
        };
        let panel = target.unwrap_or(self.focus);
        let ui = self.ws_ui_mut();
        if panel == Focus::Answers {
            ui.answers_follow_focus = false;
        }
        match panel {
            Focus::Project | Focus::Worktrees => {}
            Focus::Sidebar => ui.sidebar_scroll.scroll_by(delta),
            Focus::Question => ui.page_scroll.scroll_by(delta),
            Focus::Answers => ui.answers_scroll.scroll_by(delta),
            Focus::ActionLog => ui.action_log_scroll.scroll_by(delta),
        }
    }

    /// Scrolls whichever panel currently has focus (works for Sidebar, Question, Answers, ActionLog, Discussion, or Expanded Answers modal).
    pub fn scroll_active_panel(&mut self, delta: isize) {
        if self.modal.scroll_by(delta) {
            return;
        }
        let focus = self.focus;
        let ui = self.ws_ui_mut();
        if focus == Focus::Answers {
            ui.answers_follow_focus = false;
        }
        match focus {
            Focus::Project | Focus::Worktrees => {}
            Focus::Sidebar => ui.sidebar_scroll.scroll_by(delta),
            Focus::Question => ui.page_scroll.scroll_by(delta),
            Focus::Answers => ui.answers_scroll.scroll_by(delta),
            Focus::ActionLog => ui.action_log_scroll.scroll_by(delta),
        }
    }

    pub fn open_discussion(&mut self) {
        if self.is_readonly() {
            self.status_message = Some("Read-only session (agent disconnected)".into());
            return;
        }
        if !self.modal.is_discussion() {
            self.modal = ActiveModal::Discussion(DiscussionState::default());
        }
        self.mode = InputMode::Compose(ComposeTarget::Ask);
        self.sync_discussion_choice_selection();
    }

    pub fn close_discussion(&mut self) {
        if self.modal.is_discussion() {
            self.modal = ActiveModal::None;
        }
        self.mode = InputMode::Browse;
    }

    /// Returns `(thread_index, choices)` when the latest Discussion message is an unpicked
    /// agent message offering option buttons.
    pub fn active_discussion_choices(&self) -> Option<(usize, Vec<String>)> {
        let board = self.current_board()?;
        let last_idx = board.summary.thread.len().checked_sub(1)?;
        let msg = board.summary.thread.get(last_idx)?;
        if msg.from != crate::board::MessageFrom::Agent || msg.picked.is_some() {
            return None;
        }
        let choices = msg.choices.as_ref().filter(|c| !c.is_empty())?;
        Some((last_idx, choices.clone()))
    }

    /// Ensures the first option is active whenever a new unpicked Discussion choice message appears.
    pub fn sync_discussion_choice_selection(&mut self) {
        let active = self.active_discussion_choices();
        if let ActiveModal::Discussion(st) = &mut self.modal {
            match active {
                Some((msg_idx, choices)) => {
                    if st.choice_msg_idx != Some(msg_idx) {
                        st.choice_msg_idx = Some(msg_idx);
                        st.choice_idx = 0;
                    } else if st.choice_idx >= choices.len() {
                        st.choice_idx = choices.len().saturating_sub(1);
                    }
                }
                None => {
                    st.choice_msg_idx = None;
                    st.choice_idx = 0;
                }
            }
        }
    }

    /// True while the Discussion modal is open and awaiting a child-agent reply.
    pub fn is_discussion_replying(&self) -> bool {
        self.modal.is_discussion()
            && self.current_board().is_some_and(|b| {
                b.summary
                    .thread
                    .last()
                    .is_some_and(|m| m.from == crate::board::MessageFrom::User)
            })
    }

    pub fn active_panels(&self) -> Vec<Focus> {
        let mut panels = Vec::new();
        if !self.boards.is_empty() {
            panels.push(Focus::Project);
            if self.is_welcome_screen() {
                panels.push(Focus::Question);
                return panels;
            }
            if !self.open_worktrees_for_active_project().is_empty() {
                panels.push(Focus::Worktrees);
            }
        }
        if !self.is_sidebar_collapsed(self.layout.sidebar_area.width.max(100)) {
            panels.push(Focus::Sidebar);
        }
        panels.push(Focus::Question);
        if matches!(self.active_page, ActivePage::Question(_)) {
            panels.push(Focus::Answers);
        }
        panels.push(Focus::ActionLog);
        panels
    }

    pub fn images_for(&self, key: &str) -> &[ImageAttachment] {
        self.pending_images
            .get(key)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn current_images(&self) -> &[ImageAttachment] {
        let key = self.active_composer_key();
        self.pending_images
            .get(&key)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Parses a terminal drag-and-drop / bracketed paste payload.
    /// Image file paths are attached as base64 `ImageAttachment`s; plain text is inserted into the input.
    pub fn handle_paste(&mut self, text: String) {
        let mut attached = 0usize;
        let mut imgs = Vec::new();
        for candidate in parse_dropped_paths(&text) {
            if let Some(img) = ImageAttachment::from_path(&candidate) {
                imgs.push(img);
                attached += 1;
            }
        }
        if attached > 0 {
            if !self.modal.is_discussion() {
                self.open_discussion();
            }
            let key = self.discussion_draft_key();
            self.pending_images.entry(key).or_default().extend(imgs);
            self.status_message = Some(format!("Attached {attached} image(s)"));
        } else {
            if !self.is_composing() {
                if matches!(self.active_page, ActivePage::Question(_))
                    && !self.modal.is_discussion()
                {
                    self.focus = Focus::Answers;
                    self.enter_compose(ComposeTarget::Answer);
                } else {
                    self.open_discussion();
                }
            }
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
        if let ActiveModal::Discussion(st) = &mut self.modal {
            st.scroll.scroll_by(delta);
        }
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
        self.ws_ui_mut().page_scroll.scroll_by(delta);
    }

    /// Updates boards from SSE without losing per-page composer drafts, selections, or active page.
    pub fn apply_boards(&mut self, boards: Vec<BoardRecord>) {
        let was_empty = self.boards.is_empty();
        let prev_key = self.current_board().map(|b| b.workspace_key.clone());
        let prev_cp_len = self
            .current_board()
            .map(|b| b.checkpoints.len())
            .unwrap_or(0);
        self.boards = boards;
        if was_empty && !self.boards.is_empty() {
            let best = most_recent_board_idx(&self.boards);
            self.select_board(best);
            return;
        }
        if let Some(key) = prev_key {
            if let Some(idx) = self.boards.iter().position(|b| b.workspace_key == key) {
                self.active_workspace_idx = idx;
            } else {
                self.active_workspace_idx = most_recent_board_idx(&self.boards);
            }
        }
        let live_keys: HashSet<&str> = self
            .boards
            .iter()
            .map(|b| b.workspace_key.as_str())
            .collect();
        for keys in self.open_worktrees.values_mut() {
            keys.retain(|k| live_keys.contains(k.as_str()));
        }
        self.open_worktrees.retain(|_, v| !v.is_empty());
        self.last_project_worktree
            .retain(|_, k| live_keys.contains(k.as_str()));
        if !self.is_welcome_screen() {
            if let Some(active) = self.current_board() {
                self.last_project_worktree
                    .insert(active.project_name(), active.workspace_key.clone());
            }
        }
        if let Some((hide, cp_len)) = self
            .current_board()
            .map(|b| (b.hide_answered, b.checkpoints.len()))
        {
            self.hide_answered = hide;
            if cp_len != prev_cp_len {
                self.selected_checkpoint = cp_len.saturating_sub(1);
            } else if cp_len > 0 && self.selected_checkpoint >= cp_len {
                self.selected_checkpoint = cp_len - 1;
            }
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
            ActivePage::Todos => "todos".to_string(),
            ActivePage::Section(s) => format!("section:{s}"),
            ActivePage::Question(c) => format!("question:{c}"),
        };
        format!("{ws}:{page}")
    }

    pub fn answer_draft_key(&self) -> String {
        format!("{}:answer", self.page_key())
    }

    pub fn discussion_draft_key(&self) -> String {
        let ws = self
            .current_board()
            .map(|b| b.workspace_key.as_str())
            .unwrap_or("none");
        format!("{ws}:discussion")
    }

    pub fn active_composer_key(&self) -> String {
        if self.modal.is_discussion()
            || matches!(self.mode, InputMode::Compose(ComposeTarget::Ask))
            || !matches!(self.active_page, ActivePage::Question(_))
        {
            self.discussion_draft_key()
        } else {
            self.answer_draft_key()
        }
    }

    pub fn draft_for(&self, key: &str) -> String {
        self.drafts
            .get(key)
            .map(|ta| ta.lines().join("\n"))
            .unwrap_or_default()
    }

    pub fn current_draft(&self) -> String {
        let key = self.active_composer_key();
        self.draft_for(&key)
    }

    pub fn textarea_mut_for(&mut self, key: &str) -> &mut TextArea<'static> {
        self.drafts.entry(key.to_string()).or_default()
    }

    pub fn current_textarea_mut(&mut self) -> &mut TextArea<'static> {
        let key = self.active_composer_key();
        self.drafts.entry(key).or_default()
    }

    /// Dynamic height (including 2 border rows) for a multiline input box:
    /// expands 1..=5 content lines (height 3..=7), then scrolls internally.
    pub fn composer_height_for(&self, key: &str) -> u16 {
        let lines = self
            .drafts
            .get(key)
            .map(|ta| ta.lines().len() as u16)
            .unwrap_or(1);
        (lines + 2).clamp(3, 7)
    }

    pub fn composer_height(&self) -> u16 {
        let key = self.active_composer_key();
        self.composer_height_for(&key)
    }

    pub fn visible_sidebar_items(&self) -> Vec<SidebarItem> {
        let mut items = vec![SidebarItem::Summary, SidebarItem::Todos];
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
        self.ws_ui()
            .and_then(|u| u.selected_options.get(code))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns the checked option indices for `q`, falling back to deriving them from `q.answer`
    /// when the user hasn't toggled options locally yet.
    pub fn effective_selected(&self, q: &Question) -> Vec<usize> {
        if let Some(picks) = self.ws_ui().and_then(|u| u.selected_options.get(&q.code)) {
            return picks.clone();
        }
        let Some(ref ans) = q.answer else {
            return Vec::new();
        };
        let parts: Vec<&str> = ans.split(';').map(str::trim).collect();
        let mut out = Vec::new();
        for (idx, opt) in q.options.iter().enumerate() {
            let letter = char::from(b'A' + (idx as u8));
            let formatted = format!("{letter}. {}", opt.label);
            if parts.iter().any(|p| *p == formatted || *p == opt.label) {
                out.push(idx);
            }
        }
        out
    }

    /// Returns the letter of an already-selected option that excludes `idx`, if any.
    pub fn excluded_by(&self, q: &Question, idx: usize) -> Option<char> {
        let letter = char::from(b'A' + (idx as u8)).to_string();
        let selected = self.effective_selected(q);
        for group in &q.exclusive {
            if group.contains(&letter) {
                for &sel_idx in &selected {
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
        let initial = self.effective_selected(q);
        let entry = self
            .ws_ui_mut()
            .selected_options
            .entry(q.code.clone())
            .or_insert(initial);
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

    /// Toggles option `idx` visually and persists the local selection on the board (without logging
    /// to the Action Log — the Action Log only records conscious submissions to the session).
    pub fn toggle_and_persist_option(&mut self, idx: usize) -> Option<TuiAction> {
        if self.is_readonly() {
            self.status_message = Some("Read-only session (agent disconnected)".into());
            return None;
        }
        let record = self.current_board()?.clone();
        let ActivePage::Question(code) = self.active_page.clone() else {
            return None;
        };
        let board = record.to_board();
        let q = board.get(&code).ok()?.clone();
        self.toggle_option(&q, idx);
        let picks = self.selected_for(&code).to_vec();
        let draft = self.draft_for(&self.answer_draft_key()).trim().to_string();
        let ws = PathBuf::from(&record.workspace_dir);

        if !picks.is_empty() {
            let ans = board.choice_answer(&code, &picks).ok()?;
            let notes = if draft.is_empty() {
                q.notes.clone()
            } else {
                Some(draft)
            };
            Some(TuiAction::Answer {
                workspace_dir: ws,
                code,
                answer: ans,
                notes,
            })
        } else if !draft.is_empty() {
            Some(TuiAction::Answer {
                workspace_dir: ws,
                code,
                answer: draft,
                notes: None,
            })
        } else if q.status == QuestionStatus::Final {
            Some(TuiAction::Withdraw {
                workspace_dir: ws,
                code,
            })
        } else {
            None
        }
    }

    pub fn build_answer_action(&mut self) -> Option<TuiAction> {
        let record = self.current_board()?.clone();
        let ActivePage::Question(ref code) = self.active_page else {
            return None;
        };
        let board = record.to_board();
        let q = board.get(code).ok()?;
        let picks = self.effective_selected(q);
        let ans_key = self.answer_draft_key();
        let draft = self.draft_for(&ans_key).trim().to_string();

        let (answer, notes) = if !picks.is_empty() {
            let ans = board.choice_answer(code, &picks).ok()?;
            let n = if draft.is_empty() { None } else { Some(draft) };
            (ans, n)
        } else if !draft.is_empty() {
            (draft, None)
        } else {
            return None;
        };

        self.drafts.remove(&ans_key);

        Some(TuiAction::Answer {
            workspace_dir: PathBuf::from(&record.workspace_dir),
            code: code.clone(),
            answer,
            notes,
        })
    }

    pub fn submit_composer(&mut self) -> Option<TuiAction> {
        if matches!(self.mode, InputMode::Compose(ComposeTarget::Answer))
            && !self.modal.is_discussion()
        {
            return self.build_answer_action();
        }
        let key = self.discussion_draft_key();
        let mut text = self.draft_for(&key).trim().to_string();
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

        Some(TuiAction::Steer {
            workspace_dir: ws,
            text,
            images,
        })
    }

    fn send_plan_action(&self) -> Option<TuiAction> {
        let b = self.current_board()?;
        Some(TuiAction::SendPlan {
            workspace_dir: PathBuf::from(&b.workspace_dir),
        })
    }

    fn container_inner_at(&self, x: u16, y: u16) -> Option<Rect> {
        let hit = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        let candidates: Vec<Rect> = match &self.modal {
            ActiveModal::Discussion(_) => self.layout.discussion_window_area.into_iter().collect(),
            ActiveModal::Answers(_) => self.layout.answers_modal_area.into_iter().collect(),
            _ => {
                let mut v = Vec::new();
                if let Some(r) = self.layout.question_area {
                    v.push(r);
                }
                if let Some(r) = self.layout.answers_area {
                    v.push(r);
                }
                if let Some(r) = self.layout.action_log_area {
                    v.push(r);
                }
                if self.layout.sidebar_area.width > 0 && self.layout.sidebar_area.height > 0 {
                    v.push(self.layout.sidebar_area);
                }
                v
            }
        };
        candidates.into_iter().find(|&r| hit(r)).map(inset_border)
    }

    pub fn active_container_inner(&self) -> Option<Rect> {
        let outer = match &self.modal {
            ActiveModal::Discussion(_) => self.layout.discussion_window_area,
            ActiveModal::Answers(_) => self.layout.answers_modal_area,
            _ => match self.focus {
                Focus::Project | Focus::Worktrees => None,
                Focus::Sidebar => Some(self.layout.sidebar_area),
                Focus::Question => self.layout.question_area,
                Focus::Answers => self.layout.answers_area,
                Focus::ActionLog => self.layout.action_log_area,
            },
        }?;
        (outer.width > 2 && outer.height > 2).then(|| inset_border(outer))
    }

    pub fn extract_selection_text(&self, sel: TextSelection) -> String {
        let ((sx, sy), (ex, ey)) = normalize_points(sel.start, sel.end);
        let b = sel.bounds;
        let min_y = sy.max(b.y);
        let max_y = ey.min(b.y + b.height.saturating_sub(1));
        let mut out = Vec::new();
        for row in min_y..=max_y {
            let Some(line) = self.last_screen.get(row as usize) else {
                continue;
            };
            let c_start = if row == min_y { sx.max(b.x) } else { b.x };
            let c_end = if row == max_y {
                ex.min(b.x + b.width.saturating_sub(1))
            } else {
                b.x + b.width.saturating_sub(1)
            };
            if c_start <= c_end && (c_start as usize) < line.len() {
                let end_idx = (c_end as usize + 1).min(line.len());
                let slice: String = line[c_start as usize..end_idx].iter().collect();
                out.push(slice.trim_end().to_string());
            }
        }
        out.join("\n").trim().to_string()
    }

    pub fn copy_active_container(&mut self) -> Option<TuiAction> {
        let inner = self.active_container_inner()?;
        if inner.width == 0 || inner.height == 0 {
            return None;
        }
        let sel = TextSelection {
            start: (inner.x, inner.y),
            end: (
                inner.x + inner.width.saturating_sub(1),
                inner.y + inner.height.saturating_sub(1),
            ),
            bounds: inner,
        };
        let text = self.extract_selection_text(sel);
        if text.is_empty() {
            return None;
        }
        self.status_message = Some(format!(
            "Copied {} chars to clipboard",
            text.chars().count()
        ));
        Some(TuiAction::CopyText(text))
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        let action = self.handle_key_inner(key);
        self.guard_action(action)
    }

    fn handle_key_inner(&mut self, key: KeyEvent) -> Option<TuiAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(TuiAction::Quit);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            if self.is_readonly() {
                self.status_message = Some("Read-only session (agent disconnected)".into());
                return None;
            }
            return self.send_plan_action();
        }

        if self.modal.revert_seq().is_some() {
            return self.handle_revert_modal_key(key);
        }
        if self.modal.is_project_picker() {
            return self.handle_project_picker_key(key);
        }
        if self.modal.is_todo_detail() {
            return self.handle_todo_detail_modal_key(key);
        }

        match &self.mode {
            InputMode::Compose(_) => match key.code {
                KeyCode::Esc => {
                    if self.modal.is_discussion() {
                        self.close_discussion();
                    } else {
                        self.mode = InputMode::Browse;
                    }
                    None
                }
                KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    let key = self.active_composer_key();
                    self.pending_images.remove(&key);
                    None
                }
                KeyCode::PageDown => {
                    self.modal.scroll_by(6);
                    None
                }
                KeyCode::PageUp => {
                    self.modal.scroll_by(-6);
                    None
                }
                KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    self.modal.scroll_by(2);
                    None
                }
                KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    self.modal.scroll_by(-2);
                    None
                }
                KeyCode::Up if self.modal.is_discussion() => {
                    self.sync_discussion_choice_selection();
                    let single_line = self.current_textarea_mut().lines().len() <= 1;
                    if single_line && self.active_discussion_choices().is_some() {
                        if let ActiveModal::Discussion(st) = &mut self.modal {
                            st.choice_idx = st.choice_idx.saturating_sub(1);
                        }
                        return None;
                    }
                    self.current_textarea_mut().input(key);
                    None
                }
                KeyCode::Down if self.modal.is_discussion() => {
                    self.sync_discussion_choice_selection();
                    let single_line = self.current_textarea_mut().lines().len() <= 1;
                    if single_line {
                        if let Some((_, choices)) = self.active_discussion_choices() {
                            if let ActiveModal::Discussion(st) = &mut self.modal {
                                st.choice_idx =
                                    (st.choice_idx + 1).min(choices.len().saturating_sub(1));
                            }
                            return None;
                        }
                    }
                    self.current_textarea_mut().input(key);
                    None
                }
                KeyCode::Char(c @ '1'..='9')
                    if self.modal.is_discussion()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.sync_discussion_choice_selection();
                    let empty_input = self
                        .current_textarea_mut()
                        .lines()
                        .iter()
                        .all(|l| l.trim().is_empty());
                    if empty_input {
                        if let (Some(b), Some((msg_idx, choices))) =
                            (self.current_board(), self.active_discussion_choices())
                        {
                            let idx = (c as usize) - ('1' as usize);
                            if let Some(choice) = choices.get(idx) {
                                return Some(TuiAction::PickDiscussionChoice {
                                    workspace_dir: PathBuf::from(&b.workspace_dir),
                                    index: msg_idx,
                                    choice: choice.clone(),
                                });
                            }
                        }
                    }
                    self.current_textarea_mut().input(key);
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
                    if self.modal.is_discussion() {
                        self.sync_discussion_choice_selection();
                        let key = self.active_composer_key();
                        let empty_input = self
                            .current_textarea_mut()
                            .lines()
                            .iter()
                            .all(|l| l.trim().is_empty());
                        let no_images = self
                            .pending_images
                            .get(&key)
                            .is_none_or(|imgs| imgs.is_empty());
                        if empty_input && no_images {
                            if let (Some(b), Some((msg_idx, choices))) =
                                (self.current_board(), self.active_discussion_choices())
                            {
                                let idx = self
                                    .discussion_choice_idx()
                                    .min(choices.len().saturating_sub(1));
                                return Some(TuiAction::PickDiscussionChoice {
                                    workspace_dir: PathBuf::from(&b.workspace_dir),
                                    index: msg_idx,
                                    choice: choices[idx].clone(),
                                });
                            }
                        }
                    }
                    let action = self.submit_composer();
                    if !self.modal.is_discussion() {
                        self.mode = InputMode::Browse;
                    }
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
        if self.modal.is_answers() {
            return self.handle_answers_modal_key(key);
        }
        if self.is_welcome_screen() && self.focus != Focus::Project {
            return self.handle_welcome_key(key);
        }
        match key.code {
            KeyCode::Char('q') => return Some(TuiAction::Quit),
            KeyCode::Char('S') => return self.send_plan_action(),
            KeyCode::Char('y') => return self.copy_active_container(),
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
                if self.v2.sessions.len() > 1 {
                    return self.cycle_v2_session();
                }
                self.cycle_workspace_in_project();
            }
            KeyCode::Char('p') => {
                self.open_project_picker();
            }
            KeyCode::Char('1') => {
                self.set_active_page(ActivePage::Summary);
                self.focus = Focus::Question;
            }
            KeyCode::Char('2') | KeyCode::Char('t') => {
                self.set_active_page(ActivePage::Todos);
                self.focus = Focus::Question;
            }
            KeyCode::Char('3') => {
                let first_qa = self
                    .visible_sidebar_items()
                    .into_iter()
                    .find(|i| matches!(i, SidebarItem::Section(_) | SidebarItem::Question { .. }));
                if let Some(item) = first_qa {
                    match item {
                        SidebarItem::Section(s) => self.set_active_page(ActivePage::Section(s)),
                        SidebarItem::Question { code, .. } => {
                            self.set_active_page(ActivePage::Question(code))
                        }
                        _ => {}
                    }
                    self.focus = Focus::Sidebar;
                }
            }
            KeyCode::Char('s') if self.active_page == ActivePage::Todos => {
                self.v2.collapse_steps = !self.v2.collapse_steps;
                self.v2.selected_todo = 0;
            }
            KeyCode::Char('E')
                if self.active_page == ActivePage::Todos && self.focus == Focus::Question =>
            {
                self.v2.expanded_todos = self.v2.todos.iter().map(|t| t.id.clone()).collect();
            }
            KeyCode::Char('C')
                if self.active_page == ActivePage::Todos && self.focus == Focus::Question =>
            {
                self.v2.expanded_todos.clear();
                self.v2.selected_todo = 0;
            }
            KeyCode::Char('e')
                if self.active_page == ActivePage::Todos && self.focus == Focus::Question =>
            {
                self.open_selected_todo_modal(true);
            }
            KeyCode::Char('i') | KeyCode::Char('/') => {
                if self.is_readonly() {
                    self.status_message = Some("Read-only session (agent disconnected)".into());
                } else {
                    self.open_discussion();
                }
            }
            KeyCode::Char('n') => {
                if self.is_readonly() {
                    self.status_message = Some("Read-only session (agent disconnected)".into());
                } else if matches!(self.active_page, ActivePage::Question(_)) {
                    self.focus = Focus::Answers;
                    self.enter_compose(ComposeTarget::Answer);
                }
            }
            KeyCode::Char('r') if self.focus == Focus::ActionLog => {
                if self.is_readonly() {
                    self.status_message = Some("Read-only session (agent disconnected)".into());
                } else {
                    self.open_revert_modal();
                }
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
            KeyCode::Char('x') if self.focus == Focus::Worktrees => {
                self.close_active_worktree_tab();
            }
            KeyCode::Char('o') => {
                self.open_next_worktree_in_project();
            }
            KeyCode::Char('z') => {
                self.zoomed = !self.zoomed;
            }
            KeyCode::Char('=') => {
                self.reset_panel_sizes();
                self.status_message = Some("Panel sizes reset".into());
            }
            KeyCode::Esc => {
                if self.modal.is_discussion() {
                    self.close_discussion();
                } else if self.zoomed {
                    self.zoomed = false;
                }
            }
            KeyCode::Left
                if self.active_page == ActivePage::Todos && self.focus == Focus::Question =>
            {
                self.collapse_or_parent_selected_todo();
            }
            KeyCode::Right | KeyCode::Char('l')
                if self.active_page == ActivePage::Todos && self.focus == Focus::Question =>
            {
                self.expand_selected_todo();
            }
            KeyCode::Left => {
                if self.focus == Focus::Worktrees {
                    self.shift_workspace_in_project(-1);
                    return None;
                }
                self.rotate_focus(-1);
            }
            KeyCode::Right => {
                if self.focus == Focus::Worktrees {
                    self.shift_workspace_in_project(1);
                    return None;
                }
                self.rotate_focus(1);
            }
            KeyCode::Char(' ') => {
                if self.focus == Focus::Project {
                    self.open_project_picker();
                } else if self.focus == Focus::Worktrees {
                    self.shift_workspace_in_project(1);
                } else if self.active_page == ActivePage::Todos && self.focus == Focus::Question {
                    return self.cycle_selected_todo_status();
                } else if matches!(self.active_page, ActivePage::Question(_)) {
                    return self.toggle_and_persist_option(self.focused_option);
                }
            }
            KeyCode::Char('a') => {
                return self.answer_or_submit_focused();
            }
            KeyCode::Enter => match self.focus {
                Focus::Project => {
                    self.open_project_picker();
                }
                Focus::Worktrees | Focus::Sidebar => {
                    self.focus = if matches!(self.active_page, ActivePage::Question(_)) {
                        Focus::Answers
                    } else {
                        Focus::Question
                    };
                }
                Focus::Answers => {
                    return self.toggle_and_persist_option(self.focused_option);
                }
                Focus::Question => {
                    if self.active_page == ActivePage::Todos {
                        self.open_selected_todo_modal(false);
                        return None;
                    }
                    return self.answer_or_submit_focused();
                }
                Focus::ActionLog => {
                    self.open_revert_modal();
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
                self.open_answers_modal();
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
                Focus::Project => self.open_project_picker(),
                Focus::Worktrees => {
                    self.focus = if matches!(self.active_page, ActivePage::Question(_)) {
                        Focus::Answers
                    } else {
                        Focus::Question
                    };
                }
                Focus::Sidebar => self.move_sidebar(1),
                Focus::Answers => {
                    let count = self.current_question_option_count();
                    if count > 0 {
                        self.focused_option = (self.focused_option + 1) % count;
                        self.set_answers_follow_focus(true);
                    }
                }
                Focus::ActionLog => {
                    let count = self
                        .current_board()
                        .map(|b| b.checkpoints.len())
                        .unwrap_or(0);
                    if count > 0 {
                        self.selected_checkpoint = (self.selected_checkpoint + 1) % count;
                    }
                }
                Focus::Question => {
                    if self.active_page == ActivePage::Todos {
                        let count = self.visible_todo_ids().len();
                        if count > 0 {
                            self.v2.selected_todo = (self.v2.selected_todo + 1) % count;
                        }
                    } else {
                        self.scroll_by(1);
                    }
                }
            },
            KeyCode::Up | KeyCode::Char('k') => match self.focus {
                Focus::Project | Focus::Worktrees => {}
                Focus::Sidebar => self.move_sidebar(-1),
                Focus::Answers => {
                    let count = self.current_question_option_count();
                    if count > 0 {
                        self.focused_option = (self.focused_option + count - 1) % count;
                        self.set_answers_follow_focus(true);
                    }
                }
                Focus::ActionLog => {
                    let count = self
                        .current_board()
                        .map(|b| b.checkpoints.len())
                        .unwrap_or(0);
                    if count > 0 {
                        self.selected_checkpoint = (self.selected_checkpoint + count - 1) % count;
                    }
                }
                Focus::Question => {
                    if self.active_page == ActivePage::Todos {
                        let count = self.visible_todo_ids().len();
                        if count > 0 {
                            self.v2.selected_todo = (self.v2.selected_todo + count - 1) % count;
                        }
                    } else {
                        self.scroll_by(-1);
                    }
                }
            },
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                let idx = (c as usize) - ('1' as usize);
                if matches!(self.active_page, ActivePage::Question(_)) {
                    self.focused_option = idx;
                    return self.toggle_and_persist_option(idx);
                }
            }
            _ => {}
        }
        None
    }

    fn handle_welcome_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        let worktrees = self.active_project_worktrees();
        match key.code {
            KeyCode::Char('q') => return Some(TuiAction::Quit),
            KeyCode::Char('p') => self.open_project_picker(),
            KeyCode::Tab | KeyCode::BackTab => self.rotate_focus(1),
            KeyCode::Down | KeyCode::Char('j') => {
                if !worktrees.is_empty() {
                    self.welcome_selected = (self.welcome_selected + 1) % worktrees.len();
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if !worktrees.is_empty() {
                    self.welcome_selected =
                        (self.welcome_selected + worktrees.len() - 1) % worktrees.len();
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(wt) = worktrees.get(self.welcome_selected) {
                    self.select_board(wt.board_idx);
                }
            }
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                let idx = (c as usize) - ('1' as usize);
                if let Some(wt) = worktrees.get(idx) {
                    self.select_board(wt.board_idx);
                }
            }
            _ => {}
        }
        None
    }

    fn handle_revert_modal_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        match key.code {
            KeyCode::Enter | KeyCode::Char('y') => return self.confirm_revert_modal(),
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => {
                self.close_revert_modal();
            }
            KeyCode::Down | KeyCode::Char('j') => self.scroll_revert_modal_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_revert_modal_by(-1),
            KeyCode::PageDown => self.scroll_revert_modal_by(8),
            KeyCode::PageUp => self.scroll_revert_modal_by(-8),
            _ => {}
        }
        None
    }

    pub fn filtered_v2_sessions(&self) -> Vec<(String, Session)> {
        let q = match &self.modal {
            ActiveModal::ProjectPicker(st) => st.query.trim().to_lowercase(),
            _ => String::new(),
        };
        let proj_names: HashMap<&str, &str> = self
            .v2
            .projects
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect();
        self.v2
            .sessions
            .iter()
            .filter_map(|s| {
                let pname = proj_names
                    .get(s.project_id.as_str())
                    .copied()
                    .unwrap_or(s.project_id.as_str());
                let sname = s.name.as_deref().unwrap_or(s.id.as_str());
                if q.is_empty()
                    || pname.to_lowercase().contains(&q)
                    || sname.to_lowercase().contains(&q)
                    || s.id.to_lowercase().contains(&q)
                {
                    Some((pname.to_string(), s.clone()))
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn select_v2_session(&mut self, project_id: &str, session_id: &str) -> Option<TuiAction> {
        let proj = self
            .v2
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .cloned();
        let sess = self
            .v2
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .cloned()?;
        self.v2.project = proj;
        self.v2.session = Some(sess.clone());
        self.v2.active_task = None;
        self.v2.todos.clear();
        self.v2.expanded_todos.clear();
        self.v2.selected_todo = 0;
        let label = sess.name.as_deref().unwrap_or(sess.id.as_str());
        self.status_message = Some(format!("Switched to session '{label}'"));
        Some(TuiAction::SwitchV2Session {
            project_id: project_id.to_string(),
            session_id: session_id.to_string(),
        })
    }

    pub fn cycle_v2_session(&mut self) -> Option<TuiAction> {
        if self.v2.sessions.len() <= 1 {
            return None;
        }
        let cur_id = self.v2.session.as_ref().map(|s| s.id.as_str());
        let cur_idx = cur_id
            .and_then(|id| self.v2.sessions.iter().position(|s| s.id == id))
            .unwrap_or(0);
        let next = self.v2.sessions[(cur_idx + 1) % self.v2.sessions.len()].clone();
        self.select_v2_session(&next.project_id, &next.id)
    }

    fn handle_project_picker_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        let use_v2 = !self.v2.sessions.is_empty();
        let v2_items = if use_v2 {
            self.filtered_v2_sessions()
        } else {
            Vec::new()
        };
        let groups = if use_v2 {
            Vec::new()
        } else {
            self.filtered_projects()
        };
        let count = if use_v2 { v2_items.len() } else { groups.len() };
        match key.code {
            KeyCode::Esc => {
                self.close_project_picker();
            }
            KeyCode::Enter => {
                let selected = match &self.modal {
                    ActiveModal::ProjectPicker(st) => st.selected,
                    _ => 0,
                };
                if use_v2 {
                    if let Some((_, sess)) = v2_items.get(selected) {
                        let pid = sess.project_id.clone();
                        let sid = sess.id.clone();
                        self.close_project_picker();
                        return self.select_v2_session(&pid, &sid);
                    }
                } else if let Some(group) = groups.get(selected) {
                    let name = group.name.clone();
                    self.select_project(&name);
                }
                self.close_project_picker();
            }
            KeyCode::Down | KeyCode::Tab => {
                if count > 0 {
                    if let ActiveModal::ProjectPicker(st) = &mut self.modal {
                        st.selected = (st.selected + 1) % count;
                    }
                }
            }
            KeyCode::Up | KeyCode::BackTab => {
                if count > 0 {
                    if let ActiveModal::ProjectPicker(st) = &mut self.modal {
                        st.selected = (st.selected + count - 1) % count;
                    }
                }
            }
            KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if count > 0 {
                    if let ActiveModal::ProjectPicker(st) = &mut self.modal {
                        st.selected = (st.selected + 1) % count;
                    }
                }
            }
            KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if count > 0 {
                    if let ActiveModal::ProjectPicker(st) = &mut self.modal {
                        st.selected = (st.selected + count - 1) % count;
                    }
                }
            }
            KeyCode::Backspace => {
                if let ActiveModal::ProjectPicker(st) = &mut self.modal {
                    st.query.pop();
                    st.selected = 0;
                    st.scroll.reset();
                }
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if let ActiveModal::ProjectPicker(st) = &mut self.modal {
                    st.query.push(c);
                    st.selected = 0;
                    st.scroll.reset();
                }
            }
            _ => {}
        }
        None
    }

    fn handle_answers_modal_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('e') => {
                self.close_answers_modal();
            }
            KeyCode::Char('q') => return Some(TuiAction::Quit),
            KeyCode::Char('S') => return self.send_plan_action(),
            KeyCode::Char('y') => return self.copy_active_container(),
            KeyCode::Char('m') => {
                self.show_raw_mermaid = !self.show_raw_mermaid;
            }
            KeyCode::Char('i') | KeyCode::Char('/') => {
                self.open_discussion();
            }
            KeyCode::Char('n') => {
                self.enter_compose(ComposeTarget::Answer);
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_answers_modal_by(-8);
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
            KeyCode::Char(' ') | KeyCode::Enter => {
                return self.toggle_and_persist_option(self.focused_option);
            }
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                let idx = (c as usize) - ('1' as usize);
                self.focused_option = idx;
                if let ActiveModal::Answers(st) = &mut self.modal {
                    st.follow_focus = true;
                }
                return self.toggle_and_persist_option(idx);
            }
            KeyCode::PageDown => self.scroll_answers_modal_by(8),
            KeyCode::PageUp => self.scroll_answers_modal_by(-8),
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_answers_modal_by(8);
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.scroll_answers_modal_by(2);
            }
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.scroll_answers_modal_by(-2);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let count = self.current_question_option_count();
                if count > 0 {
                    self.focused_option = (self.focused_option + 1) % count;
                    if let ActiveModal::Answers(st) = &mut self.modal {
                        st.follow_focus = true;
                    }
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let count = self.current_question_option_count();
                if count > 0 {
                    self.focused_option = (self.focused_option + count - 1) % count;
                    if let ActiveModal::Answers(st) = &mut self.modal {
                        st.follow_focus = true;
                    }
                }
            }
            _ => {}
        }
        None
    }

    pub fn reset_panel_sizes(&mut self) {
        self.sidebar_width = 32;
        self.main_col_pct = 65;
        self.action_log_height = None;
        self.answers_height = None;
    }

    fn apply_resize_drag(&mut self, handle: ResizeHandle, col: u16, row: u16) {
        match handle {
            ResizeHandle::Sidebar => {
                let body = self.layout.body_area;
                if body.width > 0 {
                    let max_w = body.width.saturating_sub(30).max(16);
                    self.sidebar_width = col
                        .saturating_sub(body.x)
                        .saturating_add(1)
                        .clamp(16, max_w);
                }
            }
            ResizeHandle::MainVsLogHorizontal => {
                let ws = self.layout.main_area;
                if ws.width > 0 {
                    let rel_x = col.saturating_sub(ws.x).saturating_add(1);
                    let pct = ((rel_x as u32 * 100) / (ws.width as u32)) as u16;
                    self.main_col_pct = pct.clamp(25, 85);
                }
            }
            ResizeHandle::MainVsLogVertical => {
                let ws = self.layout.main_area;
                if ws.height > 0 {
                    let bottom = ws.y.saturating_add(ws.height);
                    let max_h = ws.height.saturating_sub(8).max(4);
                    self.action_log_height = Some(bottom.saturating_sub(row).clamp(4, max_h));
                }
            }
            ResizeHandle::QuestionVsAnswers => {
                let page = self.layout.question_page_area;
                if page.height > 0 {
                    let bottom = page.y.saturating_add(page.height);
                    let max_h = page.height.saturating_sub(5).max(5);
                    self.answers_height = Some(bottom.saturating_sub(row).clamp(5, max_h));
                }
            }
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Option<TuiAction> {
        let action = self.handle_mouse_inner(mouse);
        self.guard_action(action)
    }

    fn handle_mouse_inner(&mut self, mouse: MouseEvent) -> Option<TuiAction> {
        let hit_pt = |r: Rect, x: u16, y: u16| {
            x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
        };
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                self.scroll_panel_at(mouse.column, mouse.row, 3);
                return None;
            }
            MouseEventKind::ScrollUp => {
                self.scroll_panel_at(mouse.column, mouse.row, -3);
                return None;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(handle) = self.active_resize {
                    self.apply_resize_drag(handle, mouse.column, mouse.row);
                    return None;
                }
                if let Some(anchor) = self.drag_anchor {
                    if let Some(bounds) = self.container_inner_at(anchor.0, anchor.1) {
                        let clamped_start = clamp_to_rect(anchor, bounds);
                        let clamped_end = clamp_to_rect((mouse.column, mouse.row), bounds);
                        self.selection = Some(TextSelection {
                            start: clamped_start,
                            end: clamped_end,
                            bounds,
                        });
                    }
                }
                return None;
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if self.active_resize.take().is_some() {
                    return None;
                }
                self.drag_anchor = None;
                if let Some(sel) = self.selection.take() {
                    if sel.start != sel.end {
                        let text = self.extract_selection_text(sel);
                        if !text.is_empty() {
                            self.status_message = Some(format!(
                                "Copied {} chars to clipboard",
                                text.chars().count()
                            ));
                            return Some(TuiAction::CopyText(text));
                        }
                    }
                }
                return None;
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if !self.modal.is_open() {
                    if let Some(&(_, handle)) = self
                        .layout
                        .resize_handles
                        .iter()
                        .find(|&&(r, _)| hit_pt(r, mouse.column, mouse.row))
                    {
                        self.active_resize = Some(handle);
                        self.drag_anchor = None;
                        self.selection = None;
                        return None;
                    }
                }
                self.drag_anchor = Some((mouse.column, mouse.row));
                self.selection = None;
            }
            _ => return None,
        }
        let x = mouse.column;
        let y = mouse.row;
        let hit = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;

        if self.modal.revert_seq().is_some() {
            if let Some(rect) = self.layout.revert_confirm_button {
                if hit(rect) {
                    return self.confirm_revert_modal();
                }
            }
            if let Some(rect) = self.layout.revert_cancel_button {
                if hit(rect) {
                    self.close_revert_modal();
                    return None;
                }
            }
            if let Some(win) = self.layout.revert_modal_area {
                if !hit(win) {
                    self.close_revert_modal();
                }
            }
            return None;
        }

        if self.modal.is_project_picker() {
            if let Some(win) = self.layout.project_picker_area {
                if !hit(win) {
                    self.close_project_picker();
                    return None;
                }
            }
            for (rect, entry) in self.layout.project_picker_rows.clone() {
                if hit(rect) {
                    self.close_project_picker();
                    if let Some((pid, sid)) = entry.split_once('\x1f') {
                        return self.select_v2_session(pid, sid);
                    }
                    self.select_project(&entry);
                    return None;
                }
            }
            return None;
        }

        if self.modal.is_discussion() {
            if let Some(win) = self.layout.discussion_window_area {
                if !hit(win) {
                    self.close_discussion();
                    return None;
                }
            }
            for (rect, round_key) in self.layout.round_headers.clone() {
                if hit(rect) {
                    self.toggle_round_folded(&round_key);
                    return None;
                }
            }
            for (rect, msg_idx, choice) in &self.layout.choice_buttons {
                if hit(*rect) {
                    if let Some(b) = self.current_board() {
                        return Some(TuiAction::PickDiscussionChoice {
                            workspace_dir: PathBuf::from(&b.workspace_dir),
                            index: *msg_idx,
                            choice: choice.clone(),
                        });
                    }
                }
            }
            if let Some(rect) = self.layout.composer_area {
                if hit(rect) {
                    self.mode = InputMode::Compose(ComposeTarget::Ask);
                }
            }
            return None;
        }

        if self.modal.is_answers() {
            if let Some(win) = self.layout.answers_modal_area {
                if !hit(win) {
                    self.close_answers_modal();
                    return None;
                }
            }
            for &(rect, opt_idx) in &self.layout.answers_modal_option_rows {
                if hit(rect) {
                    self.focused_option = opt_idx;
                    self.mode = InputMode::Browse;
                    return self.toggle_and_persist_option(opt_idx);
                }
            }
            if let Some(rect) = self.layout.answers_modal_composer_area {
                if hit(rect) {
                    self.enter_compose(ComposeTarget::Answer);
                    return None;
                }
            }
            return None;
        }

        if let Some(rect) = self.layout.send_plan_button {
            if hit(rect) {
                return self.send_plan_action();
            }
        }

        if let Some(rect) = self.layout.project_pill_rect {
            if hit(rect) {
                self.open_project_picker();
                return None;
            }
        }

        if let Some(rect) = self.layout.add_worktree_rect {
            if hit(rect) {
                self.open_next_worktree_in_project();
                return None;
            }
        }

        for &(rect, ws_idx) in &self.layout.workspace_tabs {
            if hit(rect) {
                self.select_board(ws_idx);
                return None;
            }
        }

        if self.is_welcome_screen() {
            for &(rect, board_idx) in &self.layout.welcome_rows {
                if hit(rect) {
                    self.select_board(board_idx);
                    return None;
                }
            }
            return None;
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
                    SidebarItem::Todos => ActivePage::Todos,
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

        if let Some((_, url)) = self.layout.url_links.iter().find(|(rect, _)| hit(*rect)) {
            let url = url.clone();
            self.focus = Focus::Question;
            self.drag_anchor = None;
            self.status_message = Some(format!("Opened {url}"));
            return Some(TuiAction::OpenUrl(url));
        }

        for &(rect, opt_idx) in &self.layout.option_rows {
            if hit(rect) {
                self.focus = Focus::Answers;
                self.focused_option = opt_idx;
                return self.toggle_and_persist_option(opt_idx);
            }
        }

        if let Some(rect) = self.layout.answer_composer_area {
            if hit(rect) {
                self.focus = Focus::Answers;
                self.enter_compose(ComposeTarget::Answer);
                return None;
            }
        }

        if let Some(rect) = self.layout.revert_button {
            if hit(rect) {
                self.focus = Focus::ActionLog;
                self.open_revert_modal();
                return None;
            }
        }

        for (idx, &(rect, _seq)) in self.layout.checkpoint_rows.iter().enumerate() {
            if hit(rect) {
                self.focus = Focus::ActionLog;
                self.selected_checkpoint = idx;
                return None;
            }
        }

        if let Some(rect) = self.layout.action_log_area {
            if hit(rect) {
                self.focus = Focus::ActionLog;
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
                (SidebarItem::Todos, ActivePage::Todos) => true,
                (SidebarItem::Section(a), ActivePage::Section(b)) => a == b,
                (SidebarItem::Question { code: a, .. }, ActivePage::Question(b)) => a == b,
                _ => false,
            })
            .unwrap_or(0);
        let next_idx = (cur_idx as isize + delta).rem_euclid(items.len() as isize) as usize;
        let next_page = match &items[next_idx] {
            SidebarItem::Summary => ActivePage::Summary,
            SidebarItem::Todos => ActivePage::Todos,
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

fn inset_border(r: Rect) -> Rect {
    Rect::new(
        r.x.saturating_add(1),
        r.y.saturating_add(1),
        r.width.saturating_sub(2),
        r.height.saturating_sub(2),
    )
}

fn clamp_to_rect(pt: (u16, u16), r: Rect) -> (u16, u16) {
    let max_x = r.x.saturating_add(r.width.saturating_sub(1));
    let max_y = r.y.saturating_add(r.height.saturating_sub(1));
    (pt.0.clamp(r.x, max_x), pt.1.clamp(r.y, max_y))
}

pub(crate) fn normalize_points(a: (u16, u16), b: (u16, u16)) -> ((u16, u16), (u16, u16)) {
    if a.1 < b.1 || (a.1 == b.1 && a.0 <= b.0) {
        (a, b)
    } else {
        (b, a)
    }
}

fn most_recent_board_idx(boards: &[BoardRecord]) -> usize {
    boards
        .iter()
        .enumerate()
        .max_by(|(i_a, a), (i_b, b)| {
            compare_activity_asc(&a.updated_at, &b.updated_at).then_with(|| i_b.cmp(i_a))
        })
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

/// Compares two RFC 3339 activity timestamps in ascending chronological order (older < newer),
/// falling back to lexicographical order if either timestamp cannot be parsed.
pub(crate) fn compare_activity_asc(a: &str, b: &str) -> std::cmp::Ordering {
    match (
        chrono::DateTime::parse_from_rfc3339(a),
        chrono::DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(ta), Ok(tb)) => ta.cmp(&tb),
        _ => a.cmp(b),
    }
}

/// Formats an RFC 3339 timestamp as a compact relative activity label (`now`, `2m`, `3h`, `5d`, `2mo`).
pub fn format_relative_time(iso: &str) -> String {
    let Ok(ts) = chrono::DateTime::parse_from_rfc3339(iso) else {
        return String::new();
    };
    let secs = chrono::Utc::now()
        .signed_duration_since(ts.with_timezone(&chrono::Utc))
        .num_seconds()
        .max(0);
    if secs < 60 {
        "now".to_string()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else if secs < 86_400 * 30 {
        format!("{}d", secs / 86_400)
    } else {
        format!("{}mo", secs / (86_400 * 30))
    }
}

impl App {
    /// Returns true when attached to a v2 session that has transitioned to `SessionStatus::ReadOnly`.
    pub fn is_readonly(&self) -> bool {
        self.v2
            .session
            .as_ref()
            .is_some_and(|s| s.status == SessionStatus::ReadOnly)
    }

    /// Blocks mutating `TuiAction`s when the attached v2 session is read-only, while preserving
    /// navigation, inspection, copy, URL opening, and quit actions.
    fn guard_action(&mut self, action: Option<TuiAction>) -> Option<TuiAction> {
        let act = action?;
        if !self.is_readonly() {
            return Some(act);
        }
        match act {
            TuiAction::CopyText(_)
            | TuiAction::OpenUrl(_)
            | TuiAction::Quit
            | TuiAction::ToggleHideAnswered { .. } => Some(act),
            TuiAction::Answer { .. }
            | TuiAction::Withdraw { .. }
            | TuiAction::Steer { .. }
            | TuiAction::AskAgent { .. }
            | TuiAction::AskSection { .. }
            | TuiAction::PickChoice { .. }
            | TuiAction::PickDiscussionChoice { .. }
            | TuiAction::ArchiveBoard { .. }
            | TuiAction::RevertCheckpoint { .. }
            | TuiAction::SendPlan { .. }
            | TuiAction::UpdateTodo { .. }
            | TuiAction::SwitchV2Session { .. } => {
                self.status_message = Some("Read-only session (agent disconnected)".into());
                None
            }
        }
    }

    fn visible_todo_ids(&self) -> Vec<String> {
        crate::tui::components::pages::todos_page::visible_todo_rows(
            &self.v2.todos,
            &self.v2.expanded_todos,
            self.v2.collapse_steps,
        )
        .into_iter()
        .map(|row| row.item.id.clone())
        .collect()
    }

    fn expand_selected_todo(&mut self) {
        let rows = crate::tui::components::pages::todos_page::visible_todo_rows(
            &self.v2.todos,
            &self.v2.expanded_todos,
            self.v2.collapse_steps,
        );
        if rows.is_empty() {
            return;
        }
        let idx = self.v2.selected_todo.min(rows.len() - 1);
        let id = rows[idx].item.id.clone();
        let has_children = rows[idx].has_children;
        let is_expanded = rows[idx].is_expanded;
        if has_children && !is_expanded {
            self.v2.expanded_todos.insert(id);
        } else if has_children && is_expanded && idx + 1 < rows.len() {
            self.v2.selected_todo = idx + 1;
        }
    }

    fn collapse_or_parent_selected_todo(&mut self) {
        let rows = crate::tui::components::pages::todos_page::visible_todo_rows(
            &self.v2.todos,
            &self.v2.expanded_todos,
            self.v2.collapse_steps,
        );
        if rows.is_empty() {
            self.focus = Focus::Sidebar;
            return;
        }
        let idx = self.v2.selected_todo.min(rows.len() - 1);
        let id = rows[idx].item.id.clone();
        let parent_id = rows[idx].item.parent_id.clone();
        let is_expanded = rows[idx].is_expanded;
        if is_expanded {
            self.v2.expanded_todos.remove(&id);
        } else if let Some(pid) = parent_id {
            if let Some(pidx) = rows.iter().position(|r| r.item.id == pid) {
                self.v2.selected_todo = pidx;
            }
        } else {
            self.focus = Focus::Sidebar;
        }
    }

    fn open_todo_modal_by_id(&mut self, todo_id: String, editing_plan: bool) {
        if editing_plan && self.is_readonly() {
            self.status_message = Some("Read-only session (agent disconnected)".into());
            return;
        }
        if editing_plan {
            let initial_plan = self
                .v2
                .todos
                .iter()
                .find(|t| t.id == todo_id)
                .and_then(|t| t.plan.clone())
                .unwrap_or_default();
            let draft_key = format!("todo_plan:{todo_id}");
            let lines: Vec<String> = if initial_plan.is_empty() {
                vec![String::new()]
            } else {
                initial_plan.lines().map(ToString::to_string).collect()
            };
            self.drafts.insert(draft_key, TextArea::new(lines));
        }
        self.modal = ActiveModal::TodoDetail(
            crate::tui::components::modals::TodoDetailModalState::new(todo_id, editing_plan),
        );
    }

    fn open_selected_todo_modal(&mut self, editing_plan: bool) {
        let ids = self.visible_todo_ids();
        if ids.is_empty() {
            return;
        }
        let idx = self.v2.selected_todo.min(ids.len() - 1);
        let todo_id = ids[idx].clone();
        self.open_todo_modal_by_id(todo_id, editing_plan);
    }

    fn handle_todo_detail_modal_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        let (todo_id, editing_plan) = match &self.modal {
            ActiveModal::TodoDetail(st) => (st.todo_id.clone(), st.editing_plan),
            _ => return None,
        };
        if editing_plan {
            let draft_key = format!("todo_plan:{todo_id}");
            match key.code {
                KeyCode::Esc => {
                    if let ActiveModal::TodoDetail(st) = &mut self.modal {
                        st.editing_plan = false;
                    }
                    None
                }
                KeyCode::Enter
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        || key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    let ta = self.drafts.entry(draft_key).or_default();
                    ta.insert_newline();
                    None
                }
                KeyCode::Enter => {
                    let text = self
                        .drafts
                        .get(&draft_key)
                        .map(|ta| ta.lines().join("\n"))
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    if let Some(item) = self.v2.todos.iter_mut().find(|t| t.id == todo_id) {
                        item.plan = if text.is_empty() {
                            None
                        } else {
                            Some(text.clone())
                        };
                        item.steered_by_user = true;
                    }
                    if let ActiveModal::TodoDetail(st) = &mut self.modal {
                        st.editing_plan = false;
                    }
                    self.status_message = Some(format!("Steered plan for todo #{todo_id}"));
                    Some(TuiAction::UpdateTodo {
                        todo_id,
                        status: None,
                        plan: Some(text),
                        steered_by_user: Some(true),
                    })
                }
                _ => {
                    let ta = self.drafts.entry(draft_key).or_default();
                    ta.input(key);
                    None
                }
            }
        } else {
            let child_ids = crate::tui::components::modals::todo_detail_modal::ordered_child_ids(
                &self.v2.todos,
                &todo_id,
            );
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.modal = ActiveModal::None;
                    None
                }
                KeyCode::Backspace | KeyCode::Left => {
                    if let ActiveModal::TodoDetail(st) = &mut self.modal {
                        if let Some(prev_id) = st.history.pop() {
                            st.todo_id = prev_id;
                            st.selected_child = 0;
                            st.scroll = ScrollState::default();
                        }
                    }
                    None
                }
                KeyCode::Enter => {
                    if child_ids.is_empty() {
                        self.modal = ActiveModal::None;
                    } else if let ActiveModal::TodoDetail(st) = &mut self.modal {
                        let idx = st.selected_child.min(child_ids.len() - 1);
                        let next_id = child_ids[idx].clone();
                        st.history.push(st.todo_id.clone());
                        st.todo_id = next_id;
                        st.selected_child = 0;
                        st.scroll = ScrollState::default();
                    }
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !child_ids.is_empty() {
                        if let ActiveModal::TodoDetail(st) = &mut self.modal {
                            st.selected_child = (st.selected_child + 1) % child_ids.len();
                        }
                    } else {
                        self.modal.scroll_by(1);
                    }
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if !child_ids.is_empty() {
                        if let ActiveModal::TodoDetail(st) = &mut self.modal {
                            st.selected_child =
                                (st.selected_child + child_ids.len() - 1) % child_ids.len();
                        }
                    } else {
                        self.modal.scroll_by(-1);
                    }
                    None
                }
                KeyCode::PageDown => {
                    self.modal.scroll_by(6);
                    None
                }
                KeyCode::PageUp => {
                    self.modal.scroll_by(-6);
                    None
                }
                KeyCode::Char('e') => {
                    if self.is_readonly() {
                        self.status_message = Some("Read-only session (agent disconnected)".into());
                        return None;
                    }
                    let initial_plan = self
                        .v2
                        .todos
                        .iter()
                        .find(|t| t.id == todo_id)
                        .and_then(|t| t.plan.clone())
                        .unwrap_or_default();
                    let draft_key = format!("todo_plan:{todo_id}");
                    let lines: Vec<String> = if initial_plan.is_empty() {
                        vec![String::new()]
                    } else {
                        initial_plan.lines().map(ToString::to_string).collect()
                    };
                    self.drafts.insert(draft_key, TextArea::new(lines));
                    if let ActiveModal::TodoDetail(st) = &mut self.modal {
                        st.editing_plan = true;
                    }
                    None
                }
                KeyCode::Char(' ') => self.cycle_todo_status_by_id(&todo_id),
                _ => None,
            }
        }
    }

    fn cycle_selected_todo_status(&mut self) -> Option<TuiAction> {
        let ordered_ids = self.visible_todo_ids();
        if ordered_ids.is_empty() {
            return None;
        }
        let idx = self.v2.selected_todo.min(ordered_ids.len() - 1);
        let todo_id = ordered_ids[idx].clone();
        self.cycle_todo_status_by_id(&todo_id)
    }

    fn cycle_todo_status_by_id(&mut self, todo_id: &str) -> Option<TuiAction> {
        if self.is_readonly() {
            self.status_message = Some("Read-only session (agent disconnected)".into());
            return None;
        }
        let next_status = self
            .v2
            .todos
            .iter_mut()
            .find(|t| t.id == todo_id)
            .map(|t| {
                let next = match t.status {
                    crate::domain::TodoStatus::Pending => crate::domain::TodoStatus::InProgress,
                    crate::domain::TodoStatus::InProgress => crate::domain::TodoStatus::Completed,
                    crate::domain::TodoStatus::Completed
                    | crate::domain::TodoStatus::Blocked
                    | crate::domain::TodoStatus::Cancelled => crate::domain::TodoStatus::Pending,
                };
                t.status = next;
                t.steered_by_user = true;
                next
            })?;
        self.status_message = Some(format!(
            "Todo #{todo_id} -> {} [steered]",
            next_status.as_str()
        ));
        Some(TuiAction::UpdateTodo {
            todo_id: todo_id.to_string(),
            status: Some(next_status),
            plan: None,
            steered_by_user: Some(true),
        })
    }

    /// Update the cached catalog of all v2 projects & sessions so the user can swap between them.
    pub fn set_v2_catalog(&mut self, projects: Vec<Project>, sessions: Vec<Session>) {
        self.v2.projects = projects;
        self.v2.sessions = sessions;
    }

    /// Bootstrap v2 reactive state from `session.snapshot` / `task.snapshot` without polling `board.list`.
    pub fn apply_v2_snapshot(
        &mut self,
        project: Option<Project>,
        session: Option<Session>,
        task: Option<Task>,
        todos: Vec<TodoItem>,
        last_seq: u64,
    ) {
        self.v2.project = project;
        self.v2.session = session;
        self.v2.last_seq = self.v2.last_seq.max(last_seq);
        if let Some(t) = task {
            self.apply_v2_task_snapshot(t, todos, last_seq);
        } else {
            self.v2.active_task = None;
            self.v2.todos = todos;
        }
    }

    /// Switch the TUI's active task and todos to `task`, projecting its Q&A/summary/checkpoints
    /// into the active board view so zero `board.list` refetches are needed.
    pub fn apply_v2_task_snapshot(&mut self, task: Task, todos: Vec<TodoItem>, last_seq: u64) {
        self.v2.last_seq = self.v2.last_seq.max(last_seq);
        if let Some(existing) = self.v2.tasks.iter_mut().find(|t| t.id == task.id) {
            *existing = task.clone();
        } else {
            self.v2.tasks.push(task.clone());
        }
        self.v2.active_task = Some(task.clone());
        self.v2.todos = todos;
        self.sync_v2_task_to_board(&task);
    }

    fn sync_v2_task_to_board(&mut self, task: &Task) {
        let project_name = self
            .v2
            .project
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| task.project_id.clone());
        let workspace_dir = self
            .v2
            .project
            .as_ref()
            .and_then(|p| p.repo_root.clone())
            .unwrap_or_else(|| format!("/{project_name}/{}", task.id));
        let workspace_key = format!("v2:{}", task.id);
        let checkpoints: Vec<crate::store::Checkpoint> = task
            .checkpoints
            .iter()
            .map(|c| crate::store::Checkpoint {
                seq: c.seq,
                kind: c.kind.clone(),
                summary: c.summary.clone(),
                created_at: c.created_at.clone(),
                snapshot: None,
            })
            .collect();
        let record = BoardRecord {
            board_id: task.id.clone(),
            workspace_key: workspace_key.clone(),
            workspace_dir,
            session_id: self.v2.session.as_ref().map(|s| s.id.clone()),
            hide_answered: task.hide_answered,
            questions: task.questions.clone(),
            sections: task.sections.clone(),
            summary: task.summary.clone(),
            checkpoints,
            updated_at: task.updated_at.clone(),
            archived_at: None,
        };

        if let Some(pos) = self
            .boards
            .iter()
            .position(|b| b.workspace_key == workspace_key)
        {
            self.boards[pos] = record;
            self.active_workspace_idx = pos;
        } else {
            self.boards.push(record);
            self.active_workspace_idx = self.boards.len() - 1;
        }
        self.active_project = Some(project_name.clone());
        let open = self.open_worktrees.entry(project_name.clone()).or_default();
        if !open.contains(&workspace_key) {
            open.push(workspace_key.clone());
        }
        self.last_project_worktree
            .insert(project_name, workspace_key);
        if !matches!(self.active_page, ActivePage::Todos) {
            self.active_page = task
                .questions
                .iter()
                .find(|q| q.status == QuestionStatus::Open)
                .or_else(|| task.questions.first())
                .map(|q| ActivePage::Question(q.code.clone()))
                .unwrap_or(ActivePage::Summary);
        }
    }

    /// Apply a single typed `EventEnvelope` delta from `/v2/events` directly to `App` state.
    ///
    /// Returns `Some(task_id)` when `session.active_task` switched to a task that is not yet
    /// cached locally so the caller can fetch `task.snapshot` once.
    pub fn apply_v2_delta(&mut self, envelope: &EventEnvelope) -> Option<String> {
        if envelope.seq > 0 && envelope.seq <= self.v2.last_seq {
            return None;
        }
        self.v2.last_seq = self.v2.last_seq.max(envelope.seq);

        match &envelope.event {
            DomainEvent::ProjectUpserted { project_id, name } => {
                if let Some(ref mut proj) = self.v2.project {
                    if proj.id == *project_id {
                        proj.name = name.clone();
                    }
                } else if let Ok(proj) = Project::new(UpsertProjectInput {
                    id: project_id.clone(),
                    name: name.clone(),
                    repo_root: None,
                }) {
                    self.v2.project = Some(proj);
                }
            }
            DomainEvent::SessionAttached {
                project_id,
                session_id,
            } => {
                if !self.v2.projects.iter().any(|p| p.id == *project_id) {
                    if let Ok(proj) = Project::new(UpsertProjectInput {
                        id: project_id.clone(),
                        name: project_id.clone(),
                        repo_root: None,
                    }) {
                        self.v2.projects.push(proj);
                    }
                }
                if let Ok(sess) = Session::new(session_id, project_id, None) {
                    if let Some(existing) =
                        self.v2.sessions.iter_mut().find(|s| s.id == *session_id)
                    {
                        existing.status = SessionStatus::Live;
                    } else {
                        self.v2.sessions.insert(0, sess.clone());
                    }
                    let is_current = self
                        .v2
                        .session
                        .as_ref()
                        .is_none_or(|cur| cur.id == *session_id);
                    if is_current {
                        if self.v2.project.is_none() {
                            self.v2.project = self
                                .v2
                                .projects
                                .iter()
                                .find(|p| p.id == *project_id)
                                .cloned();
                        }
                        self.v2.session = Some(sess);
                        self.status_message =
                            Some(format!("Session '{session_id}' attached — live"));
                    }
                }
            }
            DomainEvent::SessionStatusChanged {
                session_id, status, ..
            } => {
                if let Some(existing) = self.v2.sessions.iter_mut().find(|s| s.id == *session_id) {
                    existing.status = *status;
                }
                if let Some(ref mut sess) = self.v2.session {
                    if sess.id == *session_id {
                        sess.status = *status;
                        if *status == SessionStatus::ReadOnly {
                            self.mode = InputMode::Browse;
                            if self.modal.is_discussion() || self.modal.revert_seq().is_some() {
                                self.modal = ActiveModal::None;
                            }
                            self.status_message =
                                Some("Session disconnected — read-only mode".into());
                        } else {
                            self.status_message = Some("Session reconnected — live".into());
                        }
                    }
                }
            }
            DomainEvent::SessionActiveTaskChanged {
                session_id,
                task_id,
                ..
            } => {
                if let Some(existing) = self.v2.sessions.iter_mut().find(|s| s.id == *session_id) {
                    existing.active_task_id = task_id.clone();
                }
                let is_current = self
                    .v2
                    .session
                    .as_ref()
                    .is_some_and(|sess| sess.id == *session_id);
                if !is_current {
                    return None;
                }
                if let Some(ref mut sess) = self.v2.session {
                    sess.active_task_id = task_id.clone();
                }
                match task_id {
                    Some(tid) => {
                        self.v2.todos.clear();
                        self.set_page_scroll(ScrollState::default());
                        if let Some(cached) = self.v2.tasks.iter().find(|t| t.id == *tid).cloned() {
                            self.v2.active_task = Some(cached.clone());
                            self.sync_v2_task_to_board(&cached);
                            self.status_message =
                                Some(format!("Switched to task: {}", cached.title));
                        }
                        return Some(tid.clone());
                    }
                    None => {
                        self.v2.active_task = None;
                        self.v2.todos.clear();
                        self.set_page_scroll(ScrollState::default());
                    }
                }
            }
            DomainEvent::TaskCreated { task_id, title, .. } => {
                if let Some(ref mut t) = self.v2.active_task {
                    if t.id == *task_id {
                        t.title = title.clone();
                    }
                }
            }
            DomainEvent::TaskUpdated {
                task_id, status, ..
            } => {
                if let Some(ref mut t) = self.v2.active_task {
                    if t.id == *task_id {
                        t.status = *status;
                    }
                }
            }
            DomainEvent::TodoUpserted {
                project_id,
                task_id,
                todo_id,
                title,
                status,
                steered_by_user,
                plan,
            } => {
                let parsed_status = TodoStatus::parse(status).unwrap_or(TodoStatus::Pending);
                if let Some(existing) = self.v2.todos.iter_mut().find(|t| t.id == *todo_id) {
                    existing.subject = title.clone();
                    existing.status = parsed_status;
                    existing.steered_by_user = *steered_by_user;
                    if plan.is_some() {
                        existing.plan = plan.clone();
                    }
                    existing.updated_at = envelope.occurred_at.clone();
                } else if self
                    .v2
                    .active_task
                    .as_ref()
                    .is_none_or(|t| t.id == *task_id)
                {
                    if let Ok(mut item) =
                        TodoItem::new(todo_id, project_id, task_id, TodoKind::Step, title)
                    {
                        item.status = parsed_status;
                        item.steered_by_user = *steered_by_user;
                        item.plan = plan.clone();
                        item.updated_at = envelope.occurred_at.clone();
                        self.v2.todos.push(item);
                    }
                }
            }
            DomainEvent::TodoDeleted { todo_id, .. } => {
                self.v2.todos.retain(|t| t.id != *todo_id);
            }
            DomainEvent::QuestionAnswered {
                code,
                answer,
                status,
                ..
            } => {
                if let Some(board) = self.boards.get_mut(self.active_workspace_idx) {
                    if let Some(q) = board.questions.iter_mut().find(|q| q.code == *code) {
                        q.answer = Some(answer.clone());
                        q.status = *status;
                    }
                }
            }
            DomainEvent::QuestionDropped { code, .. } => {
                if let Some(board) = self.boards.get_mut(self.active_workspace_idx) {
                    if let Some(q) = board.questions.iter_mut().find(|q| q.code == *code) {
                        q.status = QuestionStatus::Dropped;
                    }
                }
            }
            DomainEvent::SessionDetached { .. }
            | DomainEvent::QuestionAsked { .. }
            | DomainEvent::DiscussionMessageAdded { .. }
            | DomainEvent::SummaryUpdated { .. }
            | DomainEvent::CheckpointRecorded { .. } => {}
        }
        None
    }
}
