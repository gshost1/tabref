use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppError;

use super::{
    Event, Locator, NodeId, RefusalCode, Settle, Since, UncertainCode, legacy::LegacyReport,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Id(NodeId),
    Locate(Locator),
    Page,
    Css(String),
    Block(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Click { count: u8 },
    Fill { text: String },
    Type { text: String },
    Append { text: String },
    Select { option: String },
    SetChecked(bool),
    Press { key: String, in_target: bool },
    Focus,
    Hover,
    Scroll(ScrollTo),
    Upload { files: Vec<PathBuf> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollTo {
    Into(NodeId),
    By { dx: f64, dy: f64 },
    Until { text: String, dx: f64, dy: f64 },
    End { dx: f64, dy: f64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: RefusalCode,
    pub details: Value,
    pub candidates: Vec<NodeId>,
    pub legacy: Option<AppError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActOptions {
    pub follow_late_navigation: bool,
    /// Reports navigation events from LegacyEngine. MirrorEngine ignores this flag.
    #[serde(default = "ActOptions::default_report_navigation_event")]
    pub report_navigation_event: bool,
}

impl ActOptions {
    fn default_report_navigation_event() -> bool {
        true
    }
}

impl Default for ActOptions {
    fn default() -> Self {
        Self {
            follow_late_navigation: true,
            report_navigation_event: Self::default_report_navigation_event(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionOutcome {
    pub target: NodeId,
    pub delivery: Delivery,
    pub settle: Settle,
    pub changes: Since,
    pub events: Vec<Event>,
    pub readback: Option<Readback>,
    pub legacy: Option<LegacyReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Delivered { verified: bool },
    Uncertain { code: UncertainCode, details: Value },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readback {
    Field {
        value: Option<String>,
    },
    Selected {
        label: String,
        value: String,
    },
    Files {
        names: Vec<String>,
        via: String,
    },
    Scroll {
        moved_px: i32,
        at_end: bool,
        site: String,
    },
    Focus {
        focused: bool,
    },
}
