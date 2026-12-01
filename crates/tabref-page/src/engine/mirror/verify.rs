use std::collections::HashSet;

use tabref_core::{
    AppError,
    contract::{Deadline, PageModel, Since, TabId, apply},
};

use super::{MirrorEngine, live::count};

impl MirrorEngine {
    pub(super) fn verify(
        &mut self,
        tab: &TabId,
        before: Option<&PageModel>,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        if !self.recording.verifying() {
            return Ok(());
        }
        let mut opaque = HashSet::new();
        if let Some(state) = self.tabs.get_mut(tab) {
            self.connection
                .with_tab(tab, |conn, _, mirror, _| {
                    for frame in state.frames.values_mut() {
                        for &id in &frame.dom.opaque {
                            if let Some(backend) =
                                frame
                                    .ax
                                    .backend((conn, mirror, &frame.world), id, deadline)?
                            {
                                opaque.insert((frame.world.frame_id.clone(), backend));
                            }
                        }
                    }
                    Ok::<_, AppError>(())
                })
                .transpose()?;
        }
        let legacy = self.legacy().verify_model(tab, &opaque, deadline)?;
        let state = self.tabs.get(tab).ok_or_else(|| AppError::stale_ref(tab))?;
        let model = state
            .history
            .current()
            .ok_or_else(|| AppError::stale_ref(tab))?;
        let gaps = state
            .frames
            .values()
            .map(|frame| {
                count(frame.dom.opaque.len())
                    .saturating_add(u32::from(frame.shadow_gap))
                    .saturating_add(u32::from(frame.dom.nodes_left != 0))
            })
            .fold(0u32, u32::saturating_add);
        let replayed =
            before.is_none_or(|before| match state.history.changes_since(before.version) {
                Since::Changes(set) if !set.navigated && !set.overflow => {
                    apply(before, &set).as_ref() == Ok(model)
                }
                _ => true,
            });
        self.recording
            .verify(model, &legacy, (gaps, state.visibility_unchecked), replayed)
    }

    pub(super) fn before_verify(&self, tab: &TabId) -> Option<PageModel> {
        self.recording
            .verifying()
            .then(|| self.tabs.get(tab)?.history.current().cloned())
            .flatten()
    }

    pub(super) fn verify_settle(
        &mut self,
        tab: &TabId,
        before: Option<&PageModel>,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let verified = self.verify(tab, before, deadline);
        if verified.is_err() {
            let (version, unchecked) = self.tabs.get(tab).map_or((0, 0), |state| {
                (
                    state.history.current().map_or(0, |model| model.version),
                    state.visibility_unchecked,
                )
            });
            self.recording.verify_unavailable(tab, version, unchecked)?;
        }
        verified
    }

    pub(super) fn sync_and_verify(
        &mut self,
        tab: &TabId,
        before: Option<&PageModel>,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let synced = self.sync(tab, deadline);
        let verified = self.verify_settle(tab, before, deadline);
        synced.and(verified)
    }
}
