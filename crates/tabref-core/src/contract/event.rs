use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::TabId;

pub type EventCursor = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSlice {
    pub events: Vec<Event>,
    pub cursor: EventCursor,
    pub lost: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Navigated {
        url: String,
    },
    TabOpened {
        tab: TabId,
        url: String,
        opener: Option<TabId>,
    },
    Dialog {
        kind: String,
        message: String,
        answer: Value,
    },
    Download {
        id: String,
        state: String,
        path: Option<String>,
        bytes: u64,
    },
    Console {
        level: String,
        text: String,
    },
    Exception {
        text: String,
        source: Option<String>,
    },
    Request {
        id: String,
        method: String,
        url: String,
        status: Option<u16>,
        bytes: u64,
        ms: u32,
    },
}
