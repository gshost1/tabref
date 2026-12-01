use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use tabref_core::contract::{Action, BlockKind, Locator, NodeId, Refusal, RefusalCode, Target};
use tabref_core::{AccessibilityNode, ErrorCode, state};

use super::control_id;
use crate::ElementToken;

impl super::LegacyEngine<'_> {
    pub(in crate::engine) fn bind_mirror_identity(
        &mut self,
        tab: &tabref_core::contract::TabId,
        id: NodeId,
        role: String,
        name: Option<String>,
    ) {
        self.identities
            .entry(tab.clone())
            .or_default()
            .insert(id, (role, name));
    }
}

fn with_indefinite_article(role: &str) -> String {
    let article = match role.as_bytes().first().map(u8::to_ascii_lowercase) {
        Some(b'a' | b'e' | b'i' | b'o' | b'u') => "an",
        _ => "a",
    };
    format!("{article} {role}")
}

#[cfg(test)]
#[test]
fn dynamic_target_kinds_use_the_role_article() {
    assert_eq!(with_indefinite_article("button"), "a button");
    for role in [
        "image",
        "option",
        "input",
        "item",
        "article",
        "application",
        "alert",
        "alertdialog",
    ] {
        assert_eq!(with_indefinite_article(role), format!("an {role}"));
    }
}

#[derive(Serialize)]
pub(super) struct ControlDetails {
    id: NodeId,
    role: String,
    name: Option<String>,
    states: Vec<String>,
}

impl ControlDetails {
    pub(super) fn new(id: NodeId, role: &str, name: Option<&str>) -> Self {
        Self {
            id,
            role: role.into(),
            name: name.map(str::to_owned),
            states: Vec::new(),
        }
    }

    pub(super) fn from_node(id: NodeId, node: &AccessibilityNode) -> Self {
        let mut details = Self::new(id, &node.role, node.display_name());
        details.states.clone_from(&node.presentation.states);
        details
    }
}

#[derive(Default)]
pub(super) struct ResolutionDetails {
    pub(super) control: Option<ControlDetails>,
    pub(super) candidates: Vec<ControlDetails>,
    pub(super) token: Option<ElementToken>,
    pub(super) addressed: Option<NodeId>,
}

pub(super) struct ActionDetails {
    target: Target,
    verb: &'static str,
    option: Option<String>,
    pub(super) resolution: ResolutionDetails,
}

impl ActionDetails {
    pub(super) fn for_resolution(target: &Target) -> Self {
        Self {
            target: target.clone(),
            verb: "see",
            option: None,
            resolution: ResolutionDetails::default(),
        }
    }

    pub(super) fn new(target: &Target, action: &Action) -> Self {
        let verb = match action {
            Action::Click { count: 2 } => "double-click",
            Action::Click { .. } => "click",
            Action::Fill { .. } => "fill",
            Action::Type { .. } => "type",
            Action::Append { .. } => "append",
            Action::Select { .. } => "select",
            Action::SetChecked(true) => "check",
            Action::SetChecked(false) => "uncheck",
            Action::Press { .. } => "press",
            Action::Focus => "focus",
            Action::Hover => "hover",
            Action::Scroll(_) => "scroll",
            Action::Upload { .. } => "upload",
        };
        Self {
            target: target.clone(),
            verb,
            option: match action {
                Action::Select { option } => Some(option.clone()),
                _ => None,
            },
            resolution: ResolutionDetails::default(),
        }
    }

    pub(super) fn enrich(self, mut refusal: Refusal) -> Refusal {
        use RefusalCode::*;

        if let Some(error) = &refusal.legacy
            && let Some(id) = self.resolution.addressed
            && let Some((expected, actual)) = self.element_kind(error)
        {
            refusal.code = TargetKind;
            refusal.candidates = vec![id];
            let kind = actual.unwrap_or_else(|| {
                self.resolution.control.as_ref().map_or_else(
                    || "an element".to_owned(),
                    |control| with_indefinite_article(&control.role),
                )
            });
            refusal.details = json!({
                "kind": "target_kind",
                "verb": self.verb,
                "target_kind": kind,
                "expected": expected,
            });
            return refusal;
        }

        match refusal.code {
            LocateNotFound | LocateAmbiguous | LocateNthOutOfRange | LocateScopeNotFound
            | LocateNotInRecord => match self.target {
                Target::Locate(mut locator) => {
                    let parts = locator.scope.as_ref().map(|text| {
                        json!({
                            "kind": locator.scope_kind, "text": text,
                        })
                    });
                    refusal.details["query_parts"] = json!({
                        "role": locator.role, "name": locator.name,
                        "nth": locator.nth, "scope": parts,
                    });
                    if let Some(scope) = &locator.scope {
                        refusal.details["scope"] = json!(scope);
                    }
                    if refusal.code == LocateNthOutOfRange {
                        refusal.details["nth"] = json!(locator.nth.take());
                        refusal.details["matches"] = refusal.details["count"].clone();
                    }
                    refusal.details["query"] = json!(query_text(&locator));
                    if matches!(refusal.code, LocateNotFound | LocateAmbiguous) {
                        set_control_candidates(&mut refusal, &self.resolution.candidates);
                        if refusal.details["count"].is_null() {
                            refusal.details["count"] = json!(0);
                        }
                    }
                }
                Target::Block(label) => {
                    refusal.details["kind"] = json!("block");
                    refusal.details["query"] = json!(label);
                    refusal.details["label"] = json!(label);
                    if refusal.details["count"].is_null() {
                        set_block_candidates(&mut refusal, &[]);
                        refusal.details["count"] = json!(0);
                    }
                }
                _ => {}
            },
            TargetKind => {
                refusal.details["verb"] = json!(self.verb);
                if let Target::Block(label) = &self.target {
                    refusal.details["label"] = json!(label);
                }
                if let Some(kind) = match self.target {
                    Target::Block(_) => Some("a block"),
                    Target::Page => Some("the page"),
                    Target::Css(_) => Some("a selector"),
                    Target::Id(_) => Some("that ref"),
                    Target::Locate(_) => Some("a locator"),
                } {
                    refusal.details["target_kind"] = json!(kind);
                }
            }
            CdpOptionUnavailable | CdpOptionAmbiguous => {
                if let Some(option) = self.option {
                    refusal.details["query"] = json!(option);
                }
                if refusal.code == CdpOptionUnavailable
                    && refusal.details["options"].is_null()
                    && let Some(options) = refusal.details.get("all_options")
                {
                    refusal.details["options"] = options.clone();
                }
            }
            _ => {}
        }
        if matches!(
            refusal.code,
            StaleRef
                | CdpNodeGone
                | CdpClickIntercepted
                | ElementDisabled
                | ElementHidden
                | ElementNotPressable
                | ElementReadonly
                | ElementZeroSize
                | CdpNotEditable
                | CdpOptionAmbiguous
                | CdpOptionUnavailable
        ) && let Some(mut control) = self.resolution.control
        {
            if let Some(state) = match refusal.code {
                ElementDisabled => Some(state::DISABLED),
                ElementHidden => Some(state::HIDDEN),
                ElementReadonly => Some(state::READONLY),
                _ => None,
            } && !state::has_state(&control.states, state)
            {
                control.states.push(state.into());
            }
            refusal.details["target"] = json!(control);
        }
        refusal
    }

    fn element_kind(
        &self,
        error: &tabref_core::AppError,
    ) -> Option<(&'static str, Option<String>)> {
        if error.code != ErrorCode::ActionNotSupported {
            return None;
        }
        let backend = || {
            self.resolution
                .token
                .as_ref()
                .map(|token| token.backend_node_id)
        };
        let input_kind = || error.details.as_ref()?.get("input_type")?.as_str();
        match self.verb {
            "select"
                if backend().is_some_and(|id| {
                    error.message == format!("DOM node {id} is not a <select>")
                }) =>
            {
                Some(("a select", None))
            }
            "check" | "uncheck"
                if backend().is_some_and(|id| {
                    error.message == format!("DOM node {id} has no checked state")
                }) =>
            {
                Some(("a checkbox", None))
            }
            "upload" if error.kind() == Some("no_file_input") => Some(("a file input", None)),
            "type" | "append" if error.kind() == Some("cdp_whole_value_input") => Some((
                "a text field",
                Some(with_indefinite_article(&format!("{} input", input_kind()?))),
            )),
            "fill" if error.kind() == Some("cdp_input_part") => Some((
                "a whole input",
                Some(format!(
                    "a part of {}",
                    with_indefinite_article(&format!("{} input", input_kind()?))
                )),
            )),
            _ => None,
        }
    }
}

pub(super) fn set_intercepting_control(
    refusal: &mut Refusal,
    target: Option<&ElementToken>,
    tokens: Option<&HashMap<NodeId, ElementToken>>,
) {
    if refusal.code != RefusalCode::CdpClickIntercepted {
        return;
    }
    let (Some(target), Some(hit)) = (target, refusal.details["hit_backend_node_id"].as_i64())
    else {
        return;
    };
    let mut controls = tokens.into_iter().flatten().filter_map(|(&id, token)| {
        (token.target_id == target.target_id
            && token.frame_id == target.frame_id
            && token.loader_id == target.loader_id
            && token.backend_node_id == hit
            && control_id(token) == id)
            .then_some(id)
    });
    if let Some(id) = controls.next()
        && controls.next().is_none()
    {
        refusal.candidates = vec![id];
    }
}

fn query_text(locator: &Locator) -> String {
    let quote = |text| format!("\"{}\"", crate::escape_line(&crate::squash(text), true));
    let mut parts = Vec::new();
    if let Some(role) = &locator.role {
        parts.push(role.clone());
    }
    if let Some(name) = &locator.name {
        parts.push(quote(name.as_str()));
    }
    if let Some(nth) = locator.nth {
        parts.push(format!("nth {nth}"));
    }
    if let Some(scope) = &locator.scope {
        parts.push(format!(
            "{} {}",
            locator.scope_kind.keyword(),
            quote(scope.as_str())
        ));
    }
    parts.join(" ")
}

fn set_control_candidates(refusal: &mut Refusal, controls: &[ControlDetails]) {
    refusal.candidates = controls.iter().map(|control| control.id).collect();
    refusal.details["candidates"] = json!(controls);
}

#[derive(Serialize)]
pub(in crate::engine) struct BlockDetails {
    pub(in crate::engine) id: NodeId,
    pub(in crate::engine) kind: BlockKind,
    pub(in crate::engine) label: String,
}

pub(in crate::engine) fn set_block_candidates(refusal: &mut Refusal, blocks: &[BlockDetails]) {
    refusal.candidates = blocks.iter().map(|block| block.id).collect();
    refusal.details["candidates"] = json!(blocks);
}

#[cfg(test)]
#[path = "refusal_details_tests.rs"]
mod tests;
