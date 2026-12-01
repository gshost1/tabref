use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::AppError;

use super::{
    ActOptions, Action, ActionOutcome, Control, Deadline, ElementReading, Event, EventCursor,
    EventSlice, NodeId, PageModel, Refusal, Settle, Since, TabId, Target, WaitFor, WaitOutcome,
};

pub type Json = serde_json::Value;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screenshot {
    pub png: Vec<u8>,
    pub device_scale: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub model: PageModel,
    pub since: Option<Since>,
}

pub struct SharedLook {
    pub model: Arc<PageModel>,
    pub since: Option<Since>,
}

impl From<SharedLook> for Look {
    fn from(look: SharedLook) -> Self {
        Self {
            model: Arc::unwrap_or_clone(look.model),
            since: look.since,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hit {
    pub hits: usize,
    pub section: Vec<String>,
    pub line: String,
    pub control: Option<Control>,
    pub hidden: bool,
    pub expander: Option<Control>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabInfo {
    pub id: TabId,
    pub index: usize,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenOutcome {
    pub tab: TabId,
    pub url: String,
    pub title: String,
    pub settle: Settle,
    pub events: Vec<Event>,
}

pub trait Engine {
    fn look(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError>;
    fn look_shared(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<SharedLook, AppError> {
        let Look { model, since } = self.look(tab, root, since, deadline)?;
        Ok(SharedLook {
            model: model.into(),
            since,
        })
    }
    fn changes_since(&mut self, tab: &TabId, since: u64) -> Result<Since, AppError>;
    #[allow(clippy::result_large_err)]
    fn resolve(
        &mut self,
        tab: &TabId,
        target: &Target,
        action: Option<&Action>,
        deadline: Deadline,
    ) -> Result<NodeId, Refusal>;
    /// A transport failure before input was sent is a refusal.
    #[allow(
        clippy::result_large_err,
        reason = "The contract preserves the original legacy AppError inline"
    )]
    #[allow(clippy::too_many_arguments)]
    fn act(
        &mut self,
        tab: &TabId,
        target: Target,
        action: Action,
        opts: ActOptions,
        deadline: Deadline,
    ) -> Result<ActionOutcome, Refusal>;
    fn search(
        &mut self,
        tab: &TabId,
        text: &str,
        role: Option<&str>,
        deadline: Deadline,
    ) -> Result<Vec<Hit>, AppError>;
    fn read_element(
        &mut self,
        tab: &TabId,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<ElementReading, AppError>;
    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError>;
    fn eval(&mut self, tab: &TabId, expr: &str, deadline: Deadline) -> Result<Json, AppError>;
    fn screenshot(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        deadline: Deadline,
    ) -> Result<Screenshot, AppError>;
    fn tabs(&mut self, deadline: Deadline) -> Result<Vec<TabInfo>, AppError>;
    fn open(
        &mut self,
        url: &str,
        new_tab: bool,
        deadline: Deadline,
    ) -> Result<OpenOutcome, AppError>;
    fn close(&mut self, tab: &TabId) -> Result<(), AppError>;
    fn events_since(&mut self, tab: &TabId, cursor: EventCursor) -> Result<EventSlice, AppError>;
}
