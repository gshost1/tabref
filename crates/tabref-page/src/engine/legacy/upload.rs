use std::path::PathBuf;
use std::time::Instant;

use tabref_core::contract::{ActionOutcome, Deadline, Refusal, TabId, Target};

use super::super::shared::outcomes::upload_outcome;
use super::super::shared::refusals::{refusal, target_kind};
use super::super::shared::upload_css;
use super::LegacyEngine;
use super::id::element_id;
use crate::{LocateIntent, upload_files, upload_input_files};

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn upload(
        &mut self,
        tab: &TabId,
        target: Target,
        files: &[PathBuf],
        deadline: Deadline,
        details: &mut super::refusal_details::ResolutionDetails,
    ) -> Result<ActionOutcome, Refusal> {
        let started = Instant::now();
        let before = self.connection.input_sends();
        let (id, result) = match target {
            Target::Css(selector) => {
                let page = self.attach(tab, deadline).map_err(refusal)?;
                let token = upload_css::resolve(self.connection, &page, &selector, deadline)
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
        upload_outcome(id, self.version, started, result, || {
            self.connection.input_sends() != before
        })
    }
}
