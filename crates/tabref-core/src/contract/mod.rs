mod action;
mod apply;
mod block_kind;
mod changes;
mod check_order;
mod codes;
mod element_reading;
mod element_state;
mod engine;
mod event;
mod frame_skip_reason;
mod frame_stats;
mod locator;
mod model;
mod nested_removal;
mod redact;
#[doc(hidden)]
pub mod role_words;
mod scope_kind;
mod select_option;
mod settle;
mod skipped_frame;
mod state_order;
mod state_wait;
mod wait;
mod word;

pub mod legacy;

pub use crate::Deadline;
pub use action::{
    ActOptions, Action, ActionOutcome, Delivery, Readback, Refusal, ScrollTo, Target,
};
pub use apply::{ApplyError, ApplyErrorReason, apply};
pub use block_kind::BlockKind;
pub use changes::{Change, ChangeSet, Coverage, Since};
pub use check_order::check_order;
pub use codes::{RefusalCode, UncertainCode};
pub use element_reading::ElementReading;
pub use element_state::ElementState;
pub use engine::{Engine, Hit, Json, Look, OpenOutcome, Screenshot, SharedLook, TabInfo};
pub use event::{Event, EventCursor, EventSlice};
pub use frame_skip_reason::FrameSkipReason;
pub use frame_stats::FrameStats;
pub use locator::Locator;
pub use model::{
    Block, Control, Frames, Item, NodeId, PageModel, RefNode, StableKey, TabId, TruncatedFrame,
    Truncation,
};
pub use redact::{HIDDEN_VALUE, SECRET_QUERY_KEYS, redact_url};
pub use scope_kind::ScopeKind;
pub use select_option::SelectOption;
pub use settle::{EngineConfig, Settle, SettleConfig, SettleEnd};
pub use skipped_frame::SkippedFrame;
pub use state_order::STATE_ORDER;
pub use state_wait::StateWait;
pub use wait::{WaitFor, WaitOutcome};
pub use word::Word;

pub const CONTRACT_VERSION: u32 = 3;

#[cfg(test)]
mod apply_rejection_tests;
#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod check_order_tests;
#[cfg(test)]
mod receipt_serde_tests;
#[cfg(test)]
mod serde_tests;
#[cfg(test)]
mod test_model;
