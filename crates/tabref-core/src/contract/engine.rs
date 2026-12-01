use serde::{Deserialize, Serialize};

use super::{
    Action, ActionOutcome, Control, Deadline, ElementReading, Event, EventCursor, EventSlice,
    NodeId, PageModel, Refusal, Settle, Since, TabId, Target, WaitFor, WaitOutcome,
};

pub type Json = serde_json::Value;
pub type Png = Vec<u8>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub model: PageModel,
    pub since: Option<Since>,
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
    fn look(&mut self, tab: &TabId, root: Option<NodeId>, since: Option<u64>) -> Look;
    fn changes_since(&mut self, tab: &TabId, since: u64) -> Since;
    fn act(
        &mut self,
        tab: &TabId,
        target: Target,
        action: Action,
        deadline: Deadline,
    ) -> Result<ActionOutcome, Refusal>;
    fn search(&mut self, tab: &TabId, text: &str, role: Option<&str>) -> Vec<Hit>;
    fn read_element(&mut self, tab: &TabId, id: NodeId) -> ElementReading;
    fn wait(&mut self, tab: &TabId, condition: WaitFor, deadline: Deadline) -> WaitOutcome;
    fn eval(&mut self, tab: &TabId, expr: &str) -> Json;
    fn screenshot(&mut self, tab: &TabId, root: Option<NodeId>) -> Png;
    fn tabs(&mut self) -> Vec<TabInfo>;
    fn open(&mut self, url: &str, new_tab: bool) -> OpenOutcome;
    fn close(&mut self, tab: &TabId);
    fn events_since(&mut self, tab: &TabId, cursor: EventCursor) -> EventSlice;
}
