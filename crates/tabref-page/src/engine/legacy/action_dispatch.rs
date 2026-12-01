use std::path::PathBuf;
use std::time::{Duration, Instant};

use tabref_core::AppError;
use tabref_core::contract::legacy::{LegacyChecked, LegacyReadback, LegacyReport};
use tabref_core::contract::{
    Action, ActionOutcome, ChangeSet, Coverage, Deadline, Delivery, NodeId, Readback, Refusal,
    Settle, SettleEnd, Since, TabId, Target,
};

use super::LegacyEngine;
use super::id::element_id;
use super::queries::millis;
use super::refusal_details::ResolutionDetails;
use super::refusals::{delivery_after_input, input_error, refusal, target_kind};
use super::resolve::Resolved;
use crate::{
    LocateIntent, append_text, click_times, fill, hover, press_key, select_option, set_checked,
    upload_files, upload_input_files,
};

impl LegacyEngine<'_> {
    pub(super) fn dispatch(
        &mut self,
        target: &Resolved,
        action: Action,
        report: &mut LegacyReport,
        deadline: Deadline,
    ) -> Result<Option<LegacyReadback>, AppError> {
        let page = &target.page;
        let token = &target.token;
        match action {
            Action::Click { count } => {
                let point = click_times(self.connection, page, token, u32::from(count), deadline)?;
                report.point = Some((point.x, point.y));
                Ok(None)
            }
            Action::Fill { text } => fill(self.connection, page, token, &text, deadline)
                .map(|result| Some(LegacyReadback::Fill(result))),
            Action::Type { text } | Action::Append { text } => {
                append_text(self.connection, page, token, &text, deadline)
                    .map(|result| Some(LegacyReadback::Append(result)))
            }
            Action::Select { option } => {
                select_option(self.connection, page, token, &option, deadline)
                    .map(|result| Some(LegacyReadback::Select(result)))
            }
            Action::SetChecked(checked) => {
                let state = set_checked(self.connection, page, token, checked, deadline)?;
                report.checked = Some(checked_report(state, false));
                Ok(None)
            }
            Action::Hover => {
                let point = hover(self.connection, page, token, deadline)?;
                report.point = Some((point.x, point.y));
                Ok(None)
            }
            Action::Press { key, .. } => {
                press_key(self.connection, page, &key, deadline).map(|_| None)
            }
            _ => unreachable!(),
        }
    }

    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn upload(
        &mut self,
        tab: &TabId,
        target: Target,
        files: &[PathBuf],
        deadline: Deadline,
        details: &mut ResolutionDetails,
    ) -> Result<ActionOutcome, Refusal> {
        let started = Instant::now();
        let before = self.connection.input_sends();
        let (id, result) = match target {
            Target::Css(selector) => {
                let page = self.attach(tab, deadline).map_err(refusal)?;
                let token = super::upload_css::resolve(self.connection, &page, &selector, deadline)
                    .map_err(refusal)?;
                (
                    element_id(&token, "control"),
                    upload_input_files(self.connection, &page, &token, files, deadline),
                )
            }
            Target::Id(_) | Target::Locate(_) => {
                let target = self
                    .resolve(tab, target, LocateIntent::Click, deadline, Some(details))
                    .map_err(refusal)?;
                (
                    target.id,
                    upload_files(
                        self.connection,
                        &target.page,
                        &target.token,
                        files,
                        deadline,
                    ),
                )
            }
            _ => return Err(refusal(target_kind())),
        };
        match result {
            Ok(result) => Ok(standalone_outcome(
                id,
                self.version,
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
            Err(error) => standalone_error(
                id,
                self.version,
                started,
                error,
                self.connection.input_sends() != before,
            ),
        }
    }
}

pub(super) fn checked_report(checked: bool, already: bool) -> LegacyChecked {
    LegacyChecked {
        state: if checked { "checked" } else { "unchecked" }.into(),
        already,
    }
}

#[allow(clippy::result_large_err)]
pub(super) fn standalone_error(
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

pub(super) fn standalone_outcome(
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
