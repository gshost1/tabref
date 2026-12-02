use std::path::PathBuf;
use std::time::Instant;

use tabref_core::contract::{ActionOutcome, Deadline, Refusal};

use super::super::shared::outcomes::upload_outcome;
use super::LegacyEngine;
use super::resolve::Resolved;
use crate::{upload_files, upload_input_files};

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err)]
    pub(super) fn upload(
        &mut self,
        (target, explicit_input): (Resolved, bool),
        files: &[PathBuf],
        deadline: Deadline,
        started: Instant,
    ) -> Result<ActionOutcome, Refusal> {
        let before = self.connection.input_sends();
        let upload = if explicit_input {
            upload_input_files
        } else {
            upload_files
        };
        let result = upload(
            self.connection,
            &target.page,
            &target.token,
            files,
            deadline,
        );
        upload_outcome(target.id, self.version, started, result, || {
            self.connection.input_sends() != before
        })
    }
}
