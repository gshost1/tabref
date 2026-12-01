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
            ));
        }
        let mut legacy = self.legacy();
        legacy.mirror_action = true;
        for (id, (page, token)) in bindings {
            legacy.bind_mirror_token(tab, id, page, token);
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
        self.sync(tab, deadline)
            .map_err(|error| mirror_refusal(refusal(error)))?;
        if let (Target::Block(label), None) = (target, action) {
            let model = self
                .tabs
                .get(tab)
                .and_then(|state| state.history.current())
                .ok_or_else(|| mirror_refusal(refusal(AppError::stale_ref(tab))))?;
            return read_block(model, label);
        }
        let mut resolver = self.action_resolver(tab, target, action, deadline)?;
        let addressed = resolver
            .resolve(tab, target, action, deadline)
            .map_err(mirror_refusal)?;
        let token = resolver.acted_token.take();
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
