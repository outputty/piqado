pub mod projects;
pub mod questions;
pub mod sessions;
pub mod skills;
pub mod sync;
pub mod tasks;
pub mod todos;

use std::sync::Arc;
use std::time::Duration;

use crate::ports::{EventBus, Storage};

pub use projects::ProjectService;
pub use questions::QuestionService;
pub use sessions::{SessionService, DEFAULT_GRACE_PERIOD};
pub use skills::{BundledSkill, SkillFileEntry, SkillService};
pub use sync::SyncService;
pub use tasks::TaskService;
pub use todos::TodoService;

/// Composable container wiring distinct v2 application services over shared ports.
#[derive(Clone)]
pub struct ServiceRegistry {
    pub storage: Arc<dyn Storage>,
    pub events: Arc<dyn EventBus>,
    pub projects: ProjectService,
    pub sessions: SessionService,
    pub tasks: TaskService,
    pub questions: QuestionService,
    pub todos: TodoService,
    pub sync: SyncService,
}

impl ServiceRegistry {
    pub fn new(storage: Arc<dyn Storage>, events: Arc<dyn EventBus>) -> Self {
        Self::with_grace_period(storage, events, DEFAULT_GRACE_PERIOD)
    }

    pub fn with_grace_period(
        storage: Arc<dyn Storage>,
        events: Arc<dyn EventBus>,
        grace_period: Duration,
    ) -> Self {
        let projects = ProjectService::new(storage.clone(), events.clone());
        let sessions =
            SessionService::with_grace_period(storage.clone(), events.clone(), grace_period);
        let tasks = TaskService::new(storage.clone(), events.clone());
        let questions = QuestionService::new(storage.clone(), events.clone());
        let todos = TodoService::new(storage.clone(), events.clone());
        let sync = SyncService::new(storage.clone(), events.clone());
        Self {
            storage,
            events,
            projects,
            sessions,
            tasks,
            questions,
            todos,
            sync,
        }
    }
}
