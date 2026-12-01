use serde_json::json;
use tabref_core::{
    AppError, Deadline,
    contract::{Action, Engine, NodeId, PageModel, Refusal, RefusalCode, ScrollTo, TabId, Target},
};

use crate::ElementToken;

use super::super::legacy::{
    refusal_details::{BlockDetails, set_block_candidates},
    scroll::labeled_blocks,
};
use super::super::{LegacyEngine, shared::refusals::refusal};
use super::MirrorEngine;

fn mirror_refusal(error: Refusal) -> Refusal {
    Refusal {
        legacy: None,
        ..error
    }
}

impl MirrorEngine {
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
        super::super::legacy::resolve::validate_request(action, deadline)
            .map_err(mirror_refusal)?;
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
        let dom = frame.ax.dom_for_backend(token.backend_node_id)?;
        frame.projection.control_id(dom)
    }

    pub(super) fn translate_refusal(
        &mut self,
        tab: &TabId,
        mut error: Refusal,
        tokens: Vec<(NodeId, ElementToken)>,
        deadline: Deadline,
    ) -> Refusal {
        let ids: std::collections::HashMap<_, _> = tokens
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
        let remap = |id: NodeId| {
            ids.get(&id)
                .copied()
                .or_else(|| self.ids.check_id(tab, id).is_ok().then_some(id))
        };
        error.candidates = error.candidates.into_iter().filter_map(remap).collect();
        let remap_details = |entry: &mut serde_json::Value| {
            if let Some(id) = entry["id"].as_u64().map(NodeId) {
                if let Some(mapped) = remap(id) {
                    entry["id"] = json!(mapped);
                } else if let Some(entry) = entry.as_object_mut() {
                    entry.remove("id");
                }
            }
        };
        if let Some(target) = error.details.get_mut("target") {
            remap_details(target);
        }
        if let Some(candidates) = error
            .details
            .get_mut("candidates")
            .and_then(serde_json::Value::as_array_mut)
        {
            candidates.iter_mut().for_each(remap_details);
        }
        mirror_refusal(error)
    }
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
