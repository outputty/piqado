pub mod answers_modal;
pub mod discussion_modal;
pub mod discussion_options;
pub mod project_picker;
pub mod revert_modal;
pub mod todo_detail_modal;

pub use answers_modal::{render_answers_modal, AnswersModalState};
pub use discussion_modal::{render_discussion_window, DiscussionState};
pub use discussion_options::render_discussion_options;
pub use project_picker::{render_project_picker, ProjectPickerState};
pub use revert_modal::{render_revert_modal, RevertModalState};
pub use todo_detail_modal::{render_todo_detail_modal, TodoDetailModalState};

/// Exclusive modal state machine (only one modal can be open at any time).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ActiveModal {
    #[default]
    None,
    ProjectPicker(ProjectPickerState),
    Discussion(DiscussionState),
    Answers(AnswersModalState),
    Revert(RevertModalState),
    TodoDetail(TodoDetailModalState),
}

impl ActiveModal {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn is_project_picker(&self) -> bool {
        matches!(self, Self::ProjectPicker(_))
    }

    pub fn is_discussion(&self) -> bool {
        matches!(self, Self::Discussion(_))
    }

    pub fn is_answers(&self) -> bool {
        matches!(self, Self::Answers(_))
    }

    pub fn is_todo_detail(&self) -> bool {
        matches!(self, Self::TodoDetail(_))
    }

    pub fn revert_seq(&self) -> Option<i32> {
        match self {
            Self::Revert(st) => Some(st.seq),
            _ => None,
        }
    }

    pub fn scroll_by(&mut self, delta: isize) -> bool {
        match self {
            Self::None => false,
            Self::ProjectPicker(st) => {
                st.scroll.scroll_by(delta);
                true
            }
            Self::Discussion(st) => {
                st.scroll.scroll_by(delta);
                true
            }
            Self::Answers(st) => {
                st.follow_focus = false;
                st.scroll.scroll_by(delta);
                true
            }
            Self::Revert(st) => {
                st.scroll.scroll_by(delta);
                true
            }
            Self::TodoDetail(st) => {
                st.scroll.scroll_by(delta);
                true
            }
        }
    }
}
