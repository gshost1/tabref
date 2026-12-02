use std::collections::HashSet;

use tabref_core::{
    AppError,
    contract::{Deadline, PageModel, Since, TabId, apply},
};

use super::{MirrorEngine, live::count, recording::Recording};

struct Sample {
    version: u64,
    coverage: (u32, u32),
    difference: (Vec<String>, Vec<String>),
    replayed: bool,
}

impl Sample {
    fn can_catch_up(&self) -> bool {
        self.replayed && !self.difference.0.is_empty()
    }

    fn caught_up(&self, next: &Self) -> bool {
        self.version != next.version
            && self.coverage == next.coverage
            && next.replayed
            && next.difference.0.is_empty()
    }
}

impl MirrorEngine {
    pub(super) fn verify(
        &mut self,
        tab: &TabId,
        before: Option<&PageModel>,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        self.verify_current(tab, before, deadline, false)
    }

    fn verify_current(
        &mut self,
        tab: &TabId,
        before: Option<&PageModel>,
        deadline: Deadline,
        catch_up_look: bool,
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
        let sample = self.verification_sample(tab, &legacy, before)?;
        let caught_up = catch_up_look
            && sample.can_catch_up()
            && self.sync_look(tab, deadline).is_ok()
            && self
                .verification_sample(tab, &legacy, before)
                .is_ok_and(|next| sample.caught_up(&next));
        self.recording
            .verify(
                tab,
                sample.version,
                sample.coverage,
                (sample.difference, caught_up),
            )
            .inspect_err(|error| eprintln!("Mirror verification recording failed: {error}"))
    }

    fn verification_sample(
        &self,
        tab: &TabId,
        legacy: &PageModel,
        before: Option<&PageModel>,
    ) -> Result<Sample, AppError> {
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
        let mut difference = Recording::compare(model, legacy);
        if !replayed {
            difference.0.push("change replay".into());
        }
        Ok(Sample {
            version: model.version,
            coverage: (gaps, state.visibility_unchecked),
            difference,
            replayed,
        })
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
        self.verify_after_sync(tab, before, deadline, false)
    }

    pub(super) fn verify_after_sync(
        &mut self,
        tab: &TabId,
        before: Option<&PageModel>,
        deadline: Deadline,
        catch_up_look: bool,
    ) -> Result<(), AppError> {
        let verified = self.verify_current(tab, before, deadline, catch_up_look);
        if verified.is_err() {
            let (version, unchecked) = self.tabs.get(tab).map_or((0, 0), |state| {
                (
                    state.history.current().map_or(0, |model| model.version),
                    state.visibility_unchecked,
                )
            });
            self.recording
                .verify_unavailable(tab, version, unchecked)
                .inspect_err(|error| eprintln!("Mirror verification recording failed: {error}"))?;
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

#[cfg(test)]
mod tests {
    use super::Sample;

    #[test]
    fn catch_up_requires_an_advanced_exact_match_with_same_coverage() {
        let pending = Sample {
            version: 1,
            coverage: (0, 0),
            difference: (vec!["missing text".into()], Vec::new()),
            replayed: true,
        };
        let mut next = Sample {
            version: 1,
            coverage: (0, 0),
            difference: (Vec::new(), Vec::new()),
            replayed: true,
        };
        assert!(pending.can_catch_up());
        assert!(!pending.caught_up(&next));
        next.version = 2;
        assert!(pending.caught_up(&next));
        next.coverage.1 = 1;
        assert!(!pending.caught_up(&next));
        next.coverage.1 = 0;
        next.replayed = false;
        assert!(!pending.caught_up(&next));
        next.replayed = true;
        next.difference.0.push("still missing".into());
        assert!(!pending.caught_up(&next));
    }
}
