use tabref_cdp::{PageSession, current_loader};
use tabref_core::{AppError, contract::*};

use crate::ElementToken;

use super::super::{
    LegacyEngine,
    shared::refusals::{refusal, uncertain, with_fresh_marker},
};
use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn legacy(&mut self) -> LegacyEngine<'_> {
        let mut legacy = LegacyEngine::new(
            self.connection.connection(),
            self.config.clone(),
            self.download_folder.clone(),
        );
        legacy.protect_password_readback = true;
        if let Some(tab) = &self.current {
            legacy.set_current_tab(tab.clone());
        }
        legacy
    }

    pub(super) fn token(
        &mut self,
        tab: &TabId,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<(PageSession, ElementToken), AppError> {
        self.ids.check_id(tab, id).map_err(|code| {
            let error =
                AppError::stale_ref("{ref}").with_details(serde_json::json!({"kind": code}));
            if code == RefusalCode::CdpNodeGone {
                with_fresh_marker(error)
            } else {
                error
            }
        })?;
        let frame = self
            .tabs
            .get_mut(tab)
            .and_then(|tab| {
                tab.frames
                    .values_mut()
                    .find_map(|frame| Some((frame.projection.origin(id)?, frame)))
            })
            .ok_or_else(super::super::shared::refusals::target_kind)?;
        self.connection
            .with_tab(tab, |conn, page, mirror, _| {
                let (dom, frame) = frame;
                let target = if page.session_id == frame.world.session_id {
                    page.clone()
                } else {
                    let listed = tabref_cdp::list_frames(
                        conn,
                        &PageSession {
                            target_id: frame.world.frame_id.clone(),
                            session_id: frame.world.session_id.clone(),
                        },
                        deadline,
                    )?;
                    PageSession {
                        target_id: listed.first().map_or_else(
                            || frame.world.frame_id.clone(),
                            |root| root.frame_id.clone(),
                        ),
                        session_id: frame.world.session_id.clone(),
                    }
                };
                let loader_id = current_loader(conn, &target, &frame.world.frame_id, deadline)?
                    .ok_or_else(|| with_fresh_marker(AppError::stale_ref("{ref}")))?;
                let backend_node_id = frame
                    .ax
                    .backend((conn, mirror, &frame.world), dom, deadline)?
                    .ok_or_else(|| {
                        with_fresh_marker(
                            AppError::stale_ref("{ref}")
                                .with_details(serde_json::json!({"kind":"cdp_node_gone"})),
                        )
                    })?;
                let token = ElementToken {
                    target_id: target.target_id.clone(),
                    frame_id: frame.world.frame_id.clone(),
                    loader_id,
                    backend_node_id,
                };
                Ok((target, token))
            })
            .ok_or_else(|| with_fresh_marker(AppError::stale_ref("{ref}")))?
    }
}

impl Engine for MirrorEngine {
    fn look(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError> {
        if deadline.is_expired() {
            return Err(deadline.timeout_error());
        }
        let before = self.before_verify(tab);
        let synced = self.sync_look(tab, deadline);
        let verified = self.verify_settle(tab, before.as_ref(), deadline);
        synced.and(verified)?;
        self.model_look(tab, root, since)
    }

    fn changes_since(&mut self, tab: &TabId, since: u64) -> Result<Since, AppError> {
        Ok(self
            .tabs
            .get(tab)
            .map_or(Since::Gone, |state| state.history.changes_since(since)))
    }

    fn act(
        &mut self,
        tab: &TabId,
        target: Target,
        action: Action,
        _opts: ActOptions,
        deadline: Deadline,
    ) -> Result<ActionOutcome, Refusal> {
        let refuse = |error| Refusal {
            legacy: None,
            ..refusal(error)
        };
        super::super::legacy::resolve::validate_request(Some(&action), deadline).map_err(
            |error| Refusal {
                legacy: None,
                ..error
            },
        )?;
        if let Err(error) = self.sync(tab, deadline) {
            let _ = self.verify_settle(tab, None, deadline);
            return Err(refuse(error));
        }
        let before = self.before_verify(tab);
        let version = self
            .tabs
            .get(tab)
            .and_then(|state| state.history.current())
            .map(|model| model.version);
        let mut cursor = self.tabs[tab].event_log.cursor();
        let direct = match target {
            Target::Id(id) => Some(id),
            _ => None,
        };
        let scroll = match &action {
            Action::Scroll(ScrollTo::Into(id)) => Some(*id),
            _ => None,
        };
        let click = matches!(action, Action::Click { .. });
        let follow_late = matches!(
            action,
            Action::Click { .. } | Action::Press { .. } | Action::Select { .. }
        );
        #[cfg(feature = "fault-inject")]
        let sends_before = self.connection.connection().input_sends();
        let mut dispatch = None;
        let acted = (|| {
            let mut legacy = self.action_resolver(tab, &target, Some(&action), deadline)?;
            let result = legacy.act(tab, target, action, ActOptions::default(), deadline);
            dispatch = legacy.mirror_dispatch.take();
            match result {
                Ok(outcome) => Ok((outcome, legacy.acted_token.take())),
                Err(error) => {
                    let tokens = legacy.refusal_tokens(tab, &error);
                    Err(self.translate_refusal(tab, error, tokens, deadline))
                }
            }
        })();
        let start = dispatch.map(|(start, earlier, dropped)| {
            if let Some(state) = self.tabs.get_mut(tab) {
                state.event_log.observation_drops(dropped);
                for event in earlier {
                    state.event_log.absorb(tab, event, &self.config);
                }
                state.event_log.publish_responses(&self.config);
                cursor = state.event_log.cursor();
            }
            start
        });
        let (mut result, acted) = match acted {
            Ok(acted) => acted,
            Err(error) => {
                let _ = self.sync_and_verify(tab, before.as_ref(), deadline);
                return Err(error);
            }
        };
        if let Some(token) = acted
            && direct.is_none()
            && scroll.is_none()
        {
            match self
                .cached_control_id(tab, &token)
                .map_or_else(|| self.id_for_token(tab, &token, deadline), Ok)
            {
                Ok(id) => result.target = id,
                Err(error) => {
                    result.delivery = uncertain(&error);
                    result.target = self
                        .tabs
                        .get(tab)
                        .and_then(|state| state.roots)
                        .map_or(NodeId(0), |roots| roots.0);
                }
            }
        } else if direct.is_none()
            && scroll.is_none()
            && let Some(roots) = self.tabs.get(tab).and_then(|state| state.roots)
        {
            result.target = roots.0;
        }
        #[cfg(feature = "fault-inject")]
        if self.connection.connection().input_sends() > sends_before
            && matches!(result.delivery, Delivery::Delivered { .. })
        {
            self.fault_after_dispatch(tab, deadline);
        }
        let synced = if let Some(start) = start {
            let settled = self
                .settle_action(tab, start, follow_late, deadline)
                .map(|settle| {
                    result.settle = settle;
                });
            let verified = self.verify_settle(tab, before.as_ref(), deadline);
            if result.settle.end == SettleEnd::Deadline {
                settled
            } else {
                settled.and(verified)
            }
        } else {
            self.sync_and_verify(tab, before.as_ref(), deadline)
        };
        self.collect_observations(tab);
        if let Some(state) = self.tabs.get_mut(tab) {
            for event in std::mem::take(&mut result.events) {
                state.event_log.push(event, &self.config);
            }
            state.event_log.publish_responses(&self.config);
            result.events = state.event_log.since(cursor).events;
        }
        let clicked_closed_tab = click
            && matches!(result.delivery, Delivery::Delivered { .. })
            && synced.as_ref().is_err_and(tabref_cdp::is_target_gone)
            && tabref_cdp::list_page_targets(self.connection(), deadline)
                .is_ok_and(|targets| targets.iter().all(|target| target.target_id != *tab));
        if clicked_closed_tab {
            self.wait_for_action_popup(&result.events, deadline);
        }
        let synced = if clicked_closed_tab { Ok(()) } else { synced };
        if let Err(error) = synced.and_then(|()| self.recording.events(&result.events)) {
            result.delivery = uncertain(&error);
        }
        result.changes = version
            .and_then(|from| self.changes_since(tab, from).ok())
            .unwrap_or(Since::Gone);
        result.legacy = None;
        Ok(result)
    }

    fn resolve(
        &mut self,
        tab: &TabId,
        target: &Target,
        action: Option<&Action>,
        deadline: Deadline,
    ) -> Result<NodeId, Refusal> {
        self.resolve_action(tab, target, action, deadline)
    }

    fn search(
        &mut self,
        tab: &TabId,
        text: &str,
        role: Option<&str>,
        deadline: Deadline,
    ) -> Result<Vec<Hit>, AppError> {
        self.sync(tab, deadline)?;
        let found = self
            .legacy()
            .search_with_tokens(tab, text, role, deadline)?;
        found
            .into_iter()
            .map(|(mut hit, control, expander)| {
                for (field, token) in [(&mut hit.control, control), (&mut hit.expander, expander)] {
                    if let (Some(control), Some(token)) = (field.as_mut(), token)
                        && let Ok(id) = self.id_for_token(tab, &token, deadline)
                    {
                        control.id = id;
                    } else {
                        *field = None;
                    }
                }
                Ok(hit)
            })
            .collect()
    }

    fn read_element(
        &mut self,
        tab: &TabId,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<ElementReading, AppError> {
        self.sync(tab, deadline)?;
        let (page, token) = self.token(tab, id, deadline)?;
        crate::read_element(self.connection.connection(), &page, &token, deadline)
    }

    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        if deadline.is_expired() {
            return Err(deadline.timeout_error());
        }
        let before = self.before_verify(tab);
        let result = self.wait_model(tab, &condition, deadline);
        let verified = self.verify_settle(tab, before.as_ref(), deadline);
        result.and_then(|outcome| verified.map(|()| outcome))
    }

    fn eval(&mut self, tab: &TabId, expr: &str, deadline: Deadline) -> Result<Json, AppError> {
        let result = self.legacy().eval(tab, expr, deadline)?;
        self.sync(tab, deadline)?;
        Ok(result)
    }

    fn screenshot(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        deadline: Deadline,
    ) -> Result<Screenshot, AppError> {
        let binding = if let Some(id) = root {
            self.sync(tab, deadline)?;
            Some((id, self.token(tab, id, deadline)?))
        } else {
            None
        };
        let mut legacy = self.legacy();
        if let Some((id, (page, token))) = binding {
            legacy.bind_mirror_token(tab, id, page, token);
        }
        legacy.screenshot(tab, root, deadline)
    }

    fn tabs(&mut self, deadline: Deadline) -> Result<Vec<TabInfo>, AppError> {
        self.legacy().tabs(deadline)
    }

    fn open(
        &mut self,
        url: &str,
        new_tab: bool,
        deadline: Deadline,
    ) -> Result<OpenOutcome, AppError> {
        let result = self.legacy().open(url, new_tab, deadline)?;
        self.current = Some(result.tab.clone());
        self.sync(&result.tab, deadline)?;
        self.verify(&result.tab, None, deadline)?;
        self.recording.events(&result.events)?;
        Ok(result)
    }

    fn close(&mut self, tab: &TabId) -> Result<(), AppError> {
        self.legacy().close(tab)?;
        self.tabs.remove(tab);
        self.ids.forget_tab(tab);
        self.connection.release(tab, Deadline::after(250)?);
        Ok(())
    }

    fn events_since(&mut self, tab: &TabId, cursor: EventCursor) -> Result<EventSlice, AppError> {
        let deadline = Deadline::after(2_000)?;
        self.hold(tab, deadline)?;
        self.collect_observations(tab);
        self.connection.connection().poll_pending(deadline)?;
        self.collect_observations(tab);
        let state = self
            .tabs
            .get_mut(tab)
            .ok_or_else(|| AppError::stale_ref(tab))?;
        state.event_log.publish_responses(&self.config);
        let events = state.event_log.since(cursor);
        self.recording.events(&events.events)?;
        Ok(events)
    }
}
