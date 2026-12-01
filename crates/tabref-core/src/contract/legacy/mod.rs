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

use super::TabId;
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LegacyReport {
    pub page: Option<PageChanges>,
    pub settle: SettleOutcome,
    pub readback: Option<LegacyReadback>,
    pub error: Option<AppError>,
    pub url_before: String,
    pub point: Option<(f64, f64)>,
    pub checked: Option<LegacyChecked>,
    pub scroll_head: Option<LegacyScrollHead>,
    pub focus_background: bool,
    pub known: Vec<String>,
    pub late: Option<LegacyLate>,
    pub new_tab: Option<TabId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyLate {
    Followed { url: String, title: String },
    Failed { error: AppError },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyChecked {
    pub state: String,
    pub already: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyScrollHead {
    pub steps: u32,
    pub found: bool,
    pub capped: bool,
    pub end_confirmed: bool,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::serde_tests::round_trip;

    #[test]
    fn new_tab_receipt_round_trips() {
        round_trip(LegacyReport {
            new_tab: Some("tab-2".into()),
            ..LegacyReport::default()
        });
    }

    #[test]
    fn late_navigation_receipts_round_trip() {
        for late in [
            LegacyLate::Followed {
                url: "https://example.test/next".into(),
                title: "Next".into(),
            },
            LegacyLate::Failed {
                error: AppError::internal("could not read tab"),
            },
        ] {
            round_trip(late.clone());
            round_trip(LegacyReport {
                late: Some(late),
                ..LegacyReport::default()
            });
        }
    }
}
