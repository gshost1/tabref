use std::collections::HashSet;

use tabref_cdp::{PageSession, current_loader};
use tabref_core::{AppError, contract::*};

use crate::ElementToken;

use super::super::{
    LegacyEngine,
    shared::refusals::{refusal, uncertain, with_fresh_marker},
};
use super::{MirrorEngine, live::count};

impl MirrorEngine {
    fn legacy(&mut self) -> LegacyEngine<'_> {
        let mut legacy = LegacyEngine::new(self.connection.connection(), self.config.clone(), None);
        legacy.protect_password_readback = true;
        if let Some(tab) = &self.current {
            legacy.set_current_tab(tab.clone());
        }
        legacy
    }

    fn token(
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

    fn verify(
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
        self.recording.verify(model, &legacy, gaps, replayed)
    }

    fn before_verify(&self, tab: &TabId) -> Option<PageModel> {
        self.recording
            .verifying()
            .then(|| self.tabs.get(tab)?.history.current().cloned())
            .flatten()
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
        let before = self.before_verify(tab);
        self.sync(tab, deadline)?;
        self.verify(tab, before.as_ref(), deadline)?;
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
        self.sync(tab, deadline).map_err(refuse)?;
        let before = self.before_verify(tab);
        let version = self
            .tabs
            .get(tab)
            .and_then(|state| state.history.current())
            .map(|model| model.version);
        let direct = match target {
            Target::Id(id) => Some(id),
            _ => None,
        };
        let scroll = match &action {
            Action::Scroll(ScrollTo::Into(id)) => Some(*id),
            _ => None,
        };
        let mut bindings = Vec::new();
        for id in direct.into_iter().chain(scroll) {
            if let Err(code) = self.ids.check_id(tab, id) {
                return Err(Refusal {
                    code,
                    details: serde_json::json!({"node_id": id}),
                    candidates: vec![],
                    legacy: None,
                });
            }
            bindings.push((id, self.token(tab, id, deadline).map_err(refuse)?));
        }
        let mut legacy = self.legacy();
        for (id, (page, token)) in bindings {
            legacy.bind_mirror_token(tab, id, page, token);
        }
        let mut result = legacy
            .act(tab, target, action, ActOptions::default(), deadline)
            .map_err(|error| Refusal {
                legacy: None,
                ..error
            })?;
        let acted = legacy.acted_token.clone();
        if let Some(token) = acted
            && direct.is_none()
            && scroll.is_none()
        {
            match self.id_for_token(tab, &token, deadline) {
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
        }
        let synced = self
            .sync(tab, deadline)
            .and_then(|()| self.verify(tab, before.as_ref(), deadline))
            .and_then(|()| self.recording.events(&result.events));
        if let Err(error) = synced {
            result.delivery = uncertain(&error);
        }
        result.changes = version
            .and_then(|from| self.changes_since(tab, from).ok())
            .unwrap_or(Since::Gone);
        result.legacy = None;
        Ok(result)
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
        super::password::read_element(self.connection.connection(), &page, &token, deadline)
    }

    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        let before = self.before_verify(tab);
        let binding = if let WaitFor::Element {
            target: Target::Id(id),
            state,
        } = &condition
        {
            self.sync(tab, deadline)?;
            match self.token(tab, *id, deadline) {
                Ok(token) => Some((*id, token)),
                Err(error) if state.absent() && error.code == tabref_core::ErrorCode::StaleRef => {
                    self.verify(tab, before.as_ref(), deadline)?;
                    return Ok(WaitOutcome::Element(StateWait {
                        held: true,
                        now: "gone".into(),
                    }));
                }
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        let mut legacy = self.legacy();
        if let Some((id, (page, token))) = binding {
            legacy.bind_mirror_token(tab, id, page, token);
        }
        let result = legacy.wait(tab, condition, deadline)?;
        self.sync(tab, deadline)?;
        self.verify(tab, before.as_ref(), deadline)?;
        Ok(result)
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

    fn tabs(&mut self) -> Result<Vec<TabInfo>, AppError> {
        self.legacy().tabs()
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
        let events = self.legacy().events_since(tab, cursor)?;
        self.recording.events(&events.events)?;
        Ok(events)
    }
}
