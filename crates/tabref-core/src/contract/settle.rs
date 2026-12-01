use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineConfig {
    pub settle: SettleConfig,
    pub record_cap: usize,
    pub history_versions: usize,
    pub event_cap: usize,
    pub request_cap: usize,
    pub node_budget_per_frame: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            settle: SettleConfig::default(),
            record_cap: 2_000,
            history_versions: 64,
            event_cap: 1_000,
            request_cap: 500,
            node_budget_per_frame: 20_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleConfig {
    pub network_quiet_ms: u32,
    pub network_cap_ms: u32,
    pub dom_quiet_ms: u32,
    pub dom_cap_ms: u32,
    pub hard_cap_ms: u32,
}

impl Default for SettleConfig {
    fn default() -> Self {
        Self {
            network_quiet_ms: 50,
            network_cap_ms: 1_500,
            dom_quiet_ms: 30,
            dom_cap_ms: 300,
            hard_cap_ms: 5_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settle {
    pub ms: u32,
    pub end: SettleEnd,
    pub near_empty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettleEnd {
    Quiet,
    Busy,
    Capped,
    Deadline,
}
