use serde::{Deserialize, Serialize};

use super::{ElementState, Event, StateWait, Target};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitFor {
    Text(String),
    Gone(String),
    Url(String),
    Idle,
    Element { target: Target, state: ElementState },
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitOutcome {
    Text { held: bool },
    Gone { held: bool },
    Url(Option<String>),
    Idle { held: bool },
    Element(StateWait),
    Download(Option<Event>),
}
