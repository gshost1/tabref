mod append_outcome;
mod assigned_input;
mod file_input_via;
mod fill_outcome;
mod page_changes;
mod scroll_outcome;
mod select_outcome;
mod settle_outcome;
mod text_change;
mod upload_outcome;

use serde::{Deserialize, Serialize};

use crate::AppError;

pub use append_outcome::AppendOutcome;
pub use assigned_input::AssignedInput;
pub use file_input_via::FileInputVia;
pub use fill_outcome::FillOutcome;
pub use page_changes::{PageChanges, ReplacedRows};
pub use scroll_outcome::ScrollOutcome;
pub use select_outcome::SelectOutcome;
pub use settle_outcome::SettleOutcome;
pub use text_change::TextChange;
pub use upload_outcome::UploadOutcome;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyReport {
    pub page: PageChanges,
    pub settle: SettleOutcome,
    pub readback: Option<LegacyReadback>,
    pub error: Option<AppError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyReadback {
    Fill(FillOutcome),
    Append(AppendOutcome),
    Select(SelectOutcome),
    Upload(UploadOutcome),
    Scroll(ScrollOutcome),
    Focus { kept: bool },
}
