use tabref_core::contract::{Deadline, NodeId, TabId, Target};
use tabref_core::{AppError, ErrorCode};

use super::super::shared::refusals::{target_kind, with_fresh_marker};
use super::{LegacyEngine, id::element_id};
use crate::{ElementToken, LocateIntent, PageSession, locate, snapshot_page_within_budget};

pub(super) struct Resolved {
    pub(super) token: ElementToken,
    pub(super) page: PageSession,
    pub(super) id: NodeId,
    pub(super) subject: String,
    pub(super) known: Vec<String>,
}

pub(super) enum RefResolution {
    Read,
    AllowHidden,
    WaitUntilShown,
}

impl LegacyEngine<'_> {
    pub(super) fn element(
        &mut self,
        tab: &TabId,
        id: NodeId,
        intent: LocateIntent,
        deadline: Deadline,
    ) -> Result<ElementToken, AppError> {
        let resolution = if intent == LocateIntent::Read {
            RefResolution::Read
        } else {
            RefResolution::WaitUntilShown
        };
        self.resolve_id(tab, id, resolution, deadline)
    }

    pub(super) fn resolve_id(
        &mut self,
        tab: &TabId,
        id: NodeId,
        resolution: RefResolution,
        deadline: Deadline,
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
        if let Some((role, name)) = identity {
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
        } else {
            crate::act::remote_element::prove_document(self.connection, &page, &token, deadline)
                .map_err(with_fresh_marker)?;
        }
        Ok(token)
    }

    pub(super) fn resolve(
        &mut self,
        tab: &TabId,
        target: Target,
        intent: LocateIntent,
        deadline: Deadline,
    ) -> Result<Resolved, AppError> {
        let (id, token, subject, known) = match target {
            Target::Id(id) => (
                id,
                self.element(tab, id, intent, deadline)?,
                "{subject}".to_owned(),
                self.known_tokens(tab),
            ),
            Target::Locate(locator) => {
                let page = self.attach(tab, deadline)?;
                let snapshot = snapshot_page_within_budget(self.connection, &page, deadline)?;
                let found = locate(&snapshot.tree, &locator, intent)?;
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
                let known = snapshot
                    .preorder()
                    .into_iter()
                    .filter_map(|(node, _)| node.identity.retained_object.clone())
                    .collect();
                (
                    element_id(&found.token, "control"),
                    found.token,
                    subject,
                    known,
                )
            }
            _ => return Err(target_kind()),
        };
        let page = self.attach(&token.target_id, deadline)?;
        self.acted_token = Some(token.clone());
        Ok(Resolved {
            token,
            page,
            id,
            subject,
            known,
        })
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
