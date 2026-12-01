mod page_changes;
mod settle_outcome;
mod text_change;

use serde::{Deserialize, Serialize};

pub use page_changes::{PageChanges, ReplacedRows};
pub use settle_outcome::SettleOutcome;
pub use text_change::TextChange;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyReport {
    pub page: PageChanges,
    pub settle: SettleOutcome,
}
