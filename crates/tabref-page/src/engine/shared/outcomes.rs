use std::time::{Duration, Instant};

use tabref_core::AppError;
use tabref_core::contract::legacy::{LegacyChecked, LegacyReadback, LegacyReport};
use tabref_core::contract::{
    ActionOutcome, ChangeSet, Coverage, Delivery, NodeId, Readback, Refusal, Settle, SettleEnd,
    Since,
};

use super::refusals::{delivery_after_input, input_error, refusal};
use crate::UploadOutcome;

pub(in crate::engine) fn checked_report(checked: bool, already: bool) -> LegacyChecked {
    LegacyChecked {
        state: if checked { "checked" } else { "unchecked" }.into(),
        already,
    }
}

#[allow(clippy::result_large_err)]
pub(in crate::engine) fn standalone_error(
    id: NodeId,
    version: u64,
    started: Instant,
    error: AppError,
    sent: bool,
) -> Result<ActionOutcome, Refusal> {
    let error = input_error(error, sent).map_err(refusal)?;
    let mut outcome = standalone_outcome(id, version, started.elapsed(), false, (None, None));
    outcome.delivery = delivery_after_input(&error);
    if let Some(report) = &mut outcome.legacy {
        report.error = Some(error);
    }
    Ok(outcome)
}

pub(in crate::engine) fn standalone_outcome(
    id: NodeId,
    version: u64,
    elapsed: Duration,
    verified: bool,
    (readback, legacy): (Option<Readback>, Option<LegacyReadback>),
) -> ActionOutcome {
    ActionOutcome {
        target: id,
        delivery: Delivery::Delivered { verified },
        settle: Settle {
            ms: millis(elapsed),
            end: SettleEnd::Quiet,
            near_empty: false,
        },
        changes: Since::Changes(ChangeSet {
            from: version,
            to: version,
            navigated: false,
            overflow: true,
            coverage: Coverage::default(),
            churn: Vec::new(),
            records: Vec::new(),
        }),
        events: Vec::new(),
        readback,
        legacy: Some(LegacyReport {
            readback: legacy,
            ..LegacyReport::default()
        }),
    }
}

#[allow(clippy::result_large_err)]
pub(in crate::engine) fn upload_outcome(
    id: NodeId,
    version: u64,
    started: Instant,
    result: Result<UploadOutcome, AppError>,
    input_sent: impl FnOnce() -> bool,
) -> Result<ActionOutcome, Refusal> {
    match result {
        Ok(result) => Ok(standalone_outcome(
            id,
            version,
            started.elapsed(),
            result.page_reports_requested_files,
            (
                Some(Readback::Files {
                    names: result.files.clone(),
                    via: result.via.as_str().into(),
                }),
                Some(LegacyReadback::Upload(result)),
            ),
        )),
        Err(error) => standalone_error(id, version, started, error, input_sent()),
    }
}

pub(in crate::engine) fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}
