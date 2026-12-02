use tabref_core::contract::{Action, Deadline, NodeId, Refusal, ScrollTo, TabId, Target};
use tabref_core::{AppError, ErrorCode};

use super::super::shared::refusals::{refusal, target_kind, with_fresh_marker};
use super::{
    LegacyEngine,
    id::element_id,
    refusal_details::{ControlDetails, ResolutionDetails},
};
use crate::locate::locate_node::locate_with_candidates;
use crate::{ElementToken, LocateIntent, PageSession, locate, snapshot_page_within_budget};

pub(super) struct Resolved {
    pub(super) token: ElementToken,
    pub(super) page: PageSession,
    pub(super) id: NodeId,
    pub(super) subject: String,
    pub(super) known: Vec<String>,
    pub(super) css_file_input: Option<bool>,
}

pub(super) enum ResolvedTarget {
    Page(NodeId, PageSession),
    Element(Resolved),
}

impl ResolvedTarget {
    pub(super) fn id(&self) -> NodeId {
        match self {
            Self::Page(id, _) => *id,
            Self::Element(element) => element.id,
        }
    }
}

pub(super) enum RefResolution {
    Read,
    AllowHidden,
    WaitUntilShown,
}

#[allow(clippy::result_large_err)]
pub(in crate::engine) fn validate_request(
    action: Option<&Action>,
    deadline: Deadline,
) -> Result<(), Refusal> {
    if deadline.is_expired() {
        return Err(refusal(deadline.timeout_error()));
    }
    if let Some(Action::Click { count }) = action
        && !(1..=3).contains(count)
    {
        return Err(refusal(AppError::invalid_args(
            "click count must be between 1 and 3",
        )));
    }
    Ok(())
}

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn resolve_address(
        &mut self,
        tab: &TabId,
        target: &Target,
        action: Option<&Action>,
        wait_for_shown: bool,
        deadline: Deadline,
        details: &mut ResolutionDetails,
    ) -> Result<ResolvedTarget, Refusal> {
        if let Target::Block(label) = target
            && action.is_some()
        {
            let (id, page, token) = self.scroll_block(tab, label, deadline)?;
            if !matches!(action, Some(Action::Scroll(ScrollTo::Into(_)))) {
                self.acted_token = Some(token.clone());
                return Ok(ResolvedTarget::Element(Resolved {
                    id,
                    page,
                    token,
                    subject: label.clone(),
                    known: Vec::new(),
                    css_file_input: None,
                }));
            }
        }
        if let Some(Action::Scroll(ScrollTo::Into(id))) = action {
            return self
                .resolve_control(
                    tab,
                    &Target::Id(*id),
                    (LocateIntent::Click, wait_for_shown),
                    deadline,
                    Some(details),
                )
                .map(ResolvedTarget::Element)
                .map_err(refusal);
        }
        match target {
            Target::Page if action.is_some() => {
                return Ok(ResolvedTarget::Page(
                    super::id::hash(tab),
                    self.attach(tab, deadline).map_err(refusal)?,
                ));
            }
            Target::Css(selector) if action.is_some() => {
                let page = self.attach(tab, deadline).map_err(refusal)?;
                let (token, file_input) = super::super::shared::upload_css::resolve(
                    self.connection,
                    &page,
                    selector,
                    deadline,
                )
                .map_err(refusal)?;
                self.acted_token = Some(token.clone());
                return Ok(ResolvedTarget::Element(Resolved {
                    id: super::control_id(&token),
                    page,
                    token,
                    subject: selector.clone(),
                    known: Vec::new(),
                    css_file_input: Some(file_input),
                }));
            }
            _ => {}
        }
        let mut find = |intent| {
            self.resolve_control(
                tab,
                target,
                (intent, wait_for_shown),
                deadline,
                Some(details),
            )
        };
        let result = match action {
            Some(Action::Focus) if matches!(target, Target::Locate(_)) => field_then_control(find),
            Some(Action::Fill { .. } | Action::Type { .. } | Action::Append { .. }) => {
                find(LocateIntent::Fill)
            }
            Some(Action::Select { .. }) => find(LocateIntent::Select),
            Some(Action::SetChecked(_)) => find(LocateIntent::Check),
            Some(Action::Hover) => find(LocateIntent::Hover),
            Some(_) => find(LocateIntent::Click),
            None => find(LocateIntent::Read),
        };
        result.map(ResolvedTarget::Element).map_err(refusal)
    }

    pub(super) fn element(
        &mut self,
        tab: &TabId,
        id: NodeId,
        intent: LocateIntent,
        deadline: Deadline,
    ) -> Result<ElementToken, AppError> {
        self.resolve_id(tab, id, resolution_for(intent), deadline, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_id(
        &mut self,
        tab: &TabId,
        id: NodeId,
        resolution: RefResolution,
        deadline: Deadline,
        mut details: Option<&mut Option<ControlDetails>>,
    ) -> Result<ElementToken, AppError> {
        if !self
            .bound_refs
            .get(tab)
            .is_some_and(|refs| refs.contains_key(&id))
            && !self
                .tokens
                .get(tab)
                .is_some_and(|tokens| tokens.contains_key(&id))
            && !self
                .non_elements
                .get(tab)
                .is_some_and(|ids| ids.contains(&id))
        {
            self.read_model(tab, None, None, deadline)?;
        }
        let bound = self.bound_refs.get(tab).and_then(|refs| refs.get(&id));
        if bound.is_none()
            && self
                .non_elements
                .get(tab)
                .is_some_and(|ids| ids.contains(&id))
        {
            return Err(target_kind());
        }
        let token = bound
            .map(|(token, _, _)| token)
            .or_else(|| self.tokens.get(tab)?.get(&id))
            .cloned()
            .ok_or_else(|| AppError::stale_ref("{ref}"))?;
        let page = self.attach(&token.target_id, deadline)?;
        let identity = self
            .bound_refs
            .get(tab)
            .and_then(|refs| refs.get(&id))
            .map(|(_, role, name)| (role, name))
            .or_else(|| {
                self.identities
                    .get(tab)?
                    .get(&id)
                    .map(|(role, name)| (role, name))
            });
        if let (Some(details), Some((role, name))) = (details.as_deref_mut(), identity) {
            *details = Some(ControlDetails::new(id, role, name.as_deref()));
        }
        if !self.mirror_action
            && let Some((role, name)) = identity
        {
            let mut live = crate::read_node_identity(self.connection, &page, &token, deadline)
                .map_err(with_fresh_marker)?;
            if (&live.role != role || live.identity_name() != name.as_deref())
                && tabref_core::state::has_state(
                    &live.presentation.states,
                    tabref_core::state::HIDDEN,
                )
            {
                if matches!(resolution, RefResolution::AllowHidden) {
                    return Ok(token);
                }
                if matches!(resolution, RefResolution::WaitUntilShown) {
                    if let Some(blocked) = crate::wait_actionable(
                        self.connection,
                        &page,
                        &token,
                        crate::ActionNeed::Shown,
                        deadline,
                    )? {
                        return Err(blocked.error("{subject}"));
                    }
                    live = crate::read_node_identity(self.connection, &page, &token, deadline)
                        .map_err(with_fresh_marker)?;
                }
            }
            if &live.role != role || live.identity_name() != name.as_deref() {
                return Err(with_fresh_marker(
                    AppError::stale_ref_because("{ref} changed since its snapshot").with_details(
                        serde_json::json!({
                            "kind": "cdp_node_drift",
                            "captured": {"role": role, "name": name},
                            "live": {"role": live.role, "name": live.identity_name()},
                        }),
                    ),
                ));
            }
            if let Some(details) = details {
                *details = Some(ControlDetails::from_node(id, &live));
            }
        } else {
            crate::act::remote_element::prove_document(self.connection, &page, &token, deadline)
                .map_err(with_fresh_marker)?;
        }
        Ok(token)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_control(
        &mut self,
        tab: &TabId,
        target: &Target,
        (intent, acting): (LocateIntent, bool),
        deadline: Deadline,
        mut details: Option<&mut ResolutionDetails>,
    ) -> Result<Resolved, AppError> {
        let (id, token, subject, known) = match target {
            Target::Id(id) => {
                let resolution = match resolution_for(intent) {
                    RefResolution::WaitUntilShown if !acting => RefResolution::AllowHidden,
                    resolution => resolution,
                };
                (
                    *id,
                    self.resolve_id(
                        tab,
                        *id,
                        resolution,
                        deadline,
                        details.as_deref_mut().map(|details| &mut details.control),
                    )?,
                    "{subject}".to_owned(),
                    self.known_tokens(tab),
                )
            }
            Target::Locate(locator) => {
                let page = self.attach(tab, deadline)?;
                let snapshot = snapshot_page_within_budget(self.connection, &page, deadline)?;
                let found = if let Some(details) = &mut details {
                    let mut candidates = Vec::new();
                    locate_with_candidates(&snapshot.tree, locator, intent, Some(&mut candidates))
                        .inspect_err(|_| {
                        details.candidates = candidates
                            .into_iter()
                            .filter_map(|node| {
                                let token =
                                    ElementToken::parse(node.identity.retained_object.as_deref()?)
                                        .ok()?;
                                let id = super::control_id(&token);
                                if self.mirror_action {
                                    self.tokens
                                        .entry(tab.clone())
                                        .or_default()
                                        .insert(id, token);
                                }
                                Some(ControlDetails::from_node(id, node))
                            })
                            .collect();
                    })?
                } else {
                    locate(&snapshot.tree, locator, intent)?
                };
                let mut subject = found.name.map_or_else(
                    || found.role.clone(),
                    |name| format!("{} {}", found.role, quote_text(&name)),
                );
                if let Some(scope) = &locator.scope {
                    subject.push_str(&format!(
                        " {} {}",
                        locator.scope_kind.keyword(),
                        quote_text(scope)
                    ));
                }
                let id = element_id(&found.token, "control");
                let token_text = details.as_ref().map(|_| found.token.to_string());
                let known = snapshot
                    .preorder()
                    .into_iter()
                    .filter_map(|(node, _)| {
                        let token = node.identity.retained_object.as_ref()?;
                        if Some(token) == token_text.as_ref()
                            && let Some(details) = &mut details
                        {
                            details.control = Some(ControlDetails::from_node(id, node));
                        }
                        Some(token.clone())
                    })
                    .collect();
                (id, found.token, subject, known)
            }
            _ => return Err(target_kind()),
        };
        if let Some(details) = details {
            details.token = Some(token.clone());
            details.addressed = Some(id);
        }
        if self.mirror_action {
            self.tokens
                .entry(tab.clone())
                .or_default()
                .insert(id, token.clone());
        }
        let page = self.attach(&token.target_id, deadline)?;
        self.acted_token = Some(token.clone());
        Ok(Resolved {
            token,
            page,
            id,
            subject,
            known,
            css_file_input: None,
        })
    }
}

fn resolution_for(intent: LocateIntent) -> RefResolution {
    if intent == LocateIntent::Read {
        RefResolution::Read
    } else {
        RefResolution::WaitUntilShown
    }
}

pub(super) fn field_then_control<T>(
    mut find: impl FnMut(LocateIntent) -> Result<T, AppError>,
) -> Result<T, AppError> {
    match find(LocateIntent::Fill) {
        Err(error) if error.code == ErrorCode::ElementNotFound => find(LocateIntent::Click),
        result => result,
    }
}

fn quote_text(text: &str) -> String {
    format!("\"{}\"", crate::escape_line(text, true))
}
