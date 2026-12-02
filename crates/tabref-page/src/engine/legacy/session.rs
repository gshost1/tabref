use std::time::Duration;

use tabref_cdp::attach_to_target;
use tabref_core::{AppError, Deadline};

use super::LegacyEngine;
use crate::PageSession;

impl LegacyEngine<'_> {
    pub(super) fn attach(
        &mut self,
        target: &str,
        deadline: Deadline,
    ) -> Result<PageSession, AppError> {
        let page = if let Some(page) = self.adopted_sessions.get(target).or_else(|| {
            self.sessions
                .get(target)
                .filter(|page| !self.connection.is_session_detached(&page.session_id))
        }) {
            page.clone()
        } else {
            let page = attach_to_target(self.connection, target, deadline)?;
            self.sessions.insert(target.to_owned(), page.clone());
            page
        };
        if self.pending_popup_loads.remove(target) {
            let _ = tabref_cdp::wait_for_load(
                self.connection,
                &page,
                deadline.capped(Duration::from_secs(3)),
            );
        }
        Ok(page)
    }
}
