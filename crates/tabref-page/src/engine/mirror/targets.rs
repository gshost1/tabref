use std::collections::HashMap;

use serde_json::{Value, json};
use tabref_cdp::{PageSession, current_loader};
use tabref_core::{
    AppError, Deadline,
    contract::{Action, Engine, NodeId, PageModel, Refusal, RefusalCode, ScrollTo, TabId, Target},
};

use crate::ElementToken;

use super::super::legacy::{
    refusal_details::{BlockDetails, set_block_candidates},
    scroll::labeled_blocks,
};
use super::super::{
    LegacyEngine,
    shared::refusals::{refusal, with_fresh_marker},
};
use super::MirrorEngine;

fn mirror_refusal(error: Refusal) -> Refusal {
    Refusal {
        legacy: None,
        ..error
    }
}

impl MirrorEngine {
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
                tab.frames.values_mut().find_map(|frame| {
                    let source = (
                        frame.projection.native_backend(id),
                        frame.projection.origin(id),
                    );
                    (source.0.is_some() || source.1.is_some()).then_some((source, frame))
                })
            })
            .ok_or_else(super::super::shared::refusals::target_kind)?;
        self.connection
            .with_tab(tab, |conn, page, mirror, _| {
                let ((native, dom), frame) = frame;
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
                let backend_node_id = match dom {
                    Some(dom) => frame
                        .ax
                        .backend((conn, mirror, &frame.world), dom, deadline)?,
                    None => native,
                }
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

    #[allow(clippy::result_large_err)]
    pub(super) fn action_resolver(
        &mut self,
        tab: &TabId,
        target: &Target,
        action: Option<&Action>,
        deadline: Deadline,
    ) -> Result<LegacyEngine<'_>, Refusal> {
        super::super::legacy::resolve::validate_request(None, deadline).map_err(mirror_refusal)?;
        let direct = if let Target::Id(id) = target {
            Some(*id)
        } else {
            None
        };
        let scroll = if let Some(Action::Scroll(ScrollTo::Into(id))) = action {
            Some(*id)
        } else {
            None
        };
        let mut bindings = Vec::new();
        for id in direct.into_iter().chain(scroll) {
            self.ids.check_id(tab, id).map_err(|code| Refusal {
                code,
                details: serde_json::json!({"node_id": id}),
                candidates: vec![],
                legacy: None,
            })?;
            bindings.push((
                id,
                self.token(tab, id, deadline)
                    .map_err(|error| mirror_refusal(refusal(error)))?,
                self.tabs
                    .get(tab)
                    .and_then(|state| state.history.current())
                    .and_then(|model| model.ref_order.iter().find(|entry| entry.id == id))
                    .map(|entry| (entry.role.clone(), entry.name.clone())),
            ));
        }
        let mut legacy = self.legacy();
        legacy.mirror_action = true;
        for (id, (page, token), identity) in bindings {
            legacy.bind_mirror_token(tab, id, page, token);
            if let Some((role, name)) = identity {
                legacy.bind_mirror_identity(tab, id, role, name);
            }
        }
        Ok(legacy)
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn resolve_action(
        &mut self,
        tab: &TabId,
        target: &Target,
        action: Option<&Action>,
        deadline: Deadline,
    ) -> Result<NodeId, Refusal> {
        super::super::legacy::resolve::validate_request(None, deadline).map_err(mirror_refusal)?;
        self.sync(tab, deadline)
            .map_err(|error| mirror_refusal(refusal(error)))?;
        if let Target::Block(label) = target
            && !matches!(action, Some(Action::Scroll(_)))
        {
            let model = self
                .tabs
                .get(tab)
                .and_then(|state| state.history.current())
                .ok_or_else(|| mirror_refusal(refusal(AppError::stale_ref(tab))))?;
            return read_block(model, label);
        }
        let mut resolver = self.action_resolver(tab, target, action, deadline)?;
        let result = resolver.resolve(tab, target, action, deadline);
        let token = resolver.acted_token.take();
        let addressed = match result {
            Ok(id) => id,
            Err(error) => {
                let tokens = resolver.refusal_tokens(tab, &error);
                return Err(self.translate_refusal(tab, error, tokens, deadline));
            }
        };
        if let Some(token) = token
            && !matches!(target, Target::Id(_))
            && !matches!(action, Some(Action::Scroll(ScrollTo::Into(_))))
        {
            return self
                .id_for_token(tab, &token, deadline)
                .map_err(|error| mirror_refusal(refusal(error)));
        }
        if matches!(target, Target::Page)
            && let Some(roots) = self.tabs.get(tab).and_then(|state| state.roots)
        {
            return Ok(roots.0);
        }
        Ok(addressed)
    }

    pub(super) fn id_for_token(
        &mut self,
        tab: &TabId,
        token: &ElementToken,
        deadline: Deadline,
    ) -> Result<NodeId, AppError> {
        let frame = self
            .tabs
            .get(tab)
            .and_then(|state| state.frames.get(&token.frame_id))
            .ok_or_else(|| AppError::stale_ref("{ref}"))?;
        if let Some(id) = frame.projection.native_id(token.backend_node_id) {
            return Ok(id);
        }
        let dom = self
            .connection
            .with_tab(tab, |conn, _, mirror, _| {
                mirror.id_of(conn, &token.frame_id, token.backend_node_id, deadline)
            })
            .transpose()?
            .flatten()
            .ok_or_else(|| AppError::stale_ref("{ref}"))?;
        frame
            .projection
            .control_id(dom)
            .or_else(|| frame.projection.block_id(dom))
            .ok_or_else(|| AppError::stale_ref("{ref}"))
    }

    pub(super) fn cached_control_id(&self, tab: &TabId, token: &ElementToken) -> Option<NodeId> {
        let frame = self.tabs.get(tab)?.frames.get(&token.frame_id)?;
        if let Some(id) = frame.projection.native_id(token.backend_node_id) {
            return Some(id);
        }
        let dom = frame.ax.dom_for_backend(token.backend_node_id)?;
        frame.projection.control_id(dom)
    }

    pub(super) fn translate_refusal(
        &mut self,
        tab: &TabId,
        error: Refusal,
        tokens: Vec<(NodeId, ElementToken)>,
        deadline: Deadline,
    ) -> Refusal {
        let ids = tokens
            .into_iter()
            .filter_map(|(id, token)| {
                let mapped = if error.details["kind"] == "block" {
                    self.id_for_token(tab, &token, deadline).ok()
                } else {
                    self.cached_control_id(tab, &token)
                        .or_else(|| self.id_for_token(tab, &token, deadline).ok())
                };
                mapped.map(|mapped| (id, mapped))
            })
            .collect();
        remap_refusal(error, &ids)
    }
}

fn remap_refusal(mut error: Refusal, ids: &HashMap<NodeId, NodeId>) -> Refusal {
    error.candidates = error
        .candidates
        .iter()
        .filter_map(|id| ids.get(id).copied())
        .collect();
    let map_entry = |entry: &mut Value| -> bool {
        let Some(mapped) = entry["id"].as_u64().and_then(|id| ids.get(&NodeId(id))) else {
            return false;
        };
        entry["id"] = json!(mapped);
        true
    };
    if let Some(target) = error.details.get_mut("target")
        && !map_entry(target)
        && let Some(target) = target.as_object_mut()
    {
        target.remove("id");
    }
    if let Some(candidates) = error
        .details
        .get_mut("candidates")
        .and_then(Value::as_array_mut)
    {
        candidates.retain_mut(map_entry);
    }
    if error.code == RefusalCode::LocateAmbiguous && error.details.get("count").is_some() {
        error.details["count"] = json!(error.candidates.len());
    }
    mirror_refusal(error)
}

#[allow(clippy::result_large_err)]
fn read_block(model: &PageModel, label: &str) -> Result<NodeId, Refusal> {
    let mut matches = Vec::new();
    labeled_blocks(&model.body, label, &mut matches);
    labeled_blocks(&model.dialogs, label, &mut matches);
    if let [block] = matches.as_slice() {
        return Ok(block.id);
    }
    let candidates: Vec<_> = matches
        .into_iter()
        .map(|block| BlockDetails {
            id: block.id,
            kind: block.kind.clone(),
            label: label.into(),
        })
        .collect();
    let mut result = Refusal {
        code: if candidates.is_empty() {
            RefusalCode::LocateNotFound
        } else {
            RefusalCode::LocateAmbiguous
        },
        details: json!({ "kind": "block", "label": label, "query": label, "count": candidates.len() }),
        candidates: vec![],
        legacy: None,
    };
    set_block_candidates(&mut result, &candidates);
    Err(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmapped_candidate_is_dropped_even_if_it_equals_a_mapped_mirror_id() {
        let error = Refusal {
            code: RefusalCode::LocateAmbiguous,
            details: json!({
                "count": 2,
                "candidates": [{ "id": 1, "name": "Mapped" }, { "id": 2, "name": "Unmapped" }],
            }),
            candidates: vec![NodeId(1), NodeId(2)],
            legacy: None,
        };
        let result = remap_refusal(error, &HashMap::from([(NodeId(1), NodeId(2))]));
        assert_eq!(result.candidates, [NodeId(2)]);
        assert_eq!(
            result.details,
            json!({ "count": 1, "candidates": [{ "id": 2, "name": "Mapped" }] })
        );
    }

    #[test]
    fn remapping_preserves_not_found_and_nth_match_counts() {
        let ids = HashMap::from([(NodeId(1), NodeId(2))]);
        let not_found = remap_refusal(
            Refusal {
                code: RefusalCode::LocateNotFound,
                details: json!({
                    "count": 0,
                    "candidates": [{ "id": 1, "name": "Similar" }],
                }),
                candidates: vec![NodeId(1)],
                legacy: None,
            },
            &ids,
        );
        assert_eq!(not_found.candidates, [NodeId(2)]);
        assert_eq!(
            not_found.details,
            json!({ "count": 0, "candidates": [{ "id": 2, "name": "Similar" }] })
        );

        let nth_out_of_range = remap_refusal(
            Refusal {
                code: RefusalCode::LocateNthOutOfRange,
                details: json!({ "count": 2, "matches": 2, "nth": 3 }),
                candidates: vec![],
                legacy: None,
            },
            &ids,
        );
        assert!(nth_out_of_range.candidates.is_empty());
        assert_eq!(
            nth_out_of_range.details,
            json!({ "count": 2, "matches": 2, "nth": 3 })
        );
    }
}
