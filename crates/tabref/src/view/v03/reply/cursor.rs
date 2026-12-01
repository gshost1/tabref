use serde::{Deserialize, Serialize};
use tabref_core::contract::NodeId;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Cursor {
    pub(crate) version: u64,
    pub(crate) shown: Shown,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct Shown {
    pub(crate) ids: Vec<NodeId>,
    pub(crate) cuts: Vec<CutRegion>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct CutRegion {
    pub(crate) ids: Vec<NodeId>,
    pub(crate) command: String,
}
