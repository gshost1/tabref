use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActionOutcome, Block, Item, NodeId, PageModel, Readback, Refusal, ScrollTo, TabId,
};
use tabref_core::{AppError, Deadline, ErrorCode};

use super::super::shared::outcomes::{standalone_error, standalone_outcome};
use super::super::shared::refusals::refusal;
use super::super::shared::scroll::{is_scrollable, movement, scroll_loop, visible_text};
use super::LegacyEngine;
use super::refusal_details::{BlockDetails, set_block_candidates};
use super::resolve::ResolvedTarget;
use crate::act::scroll::NOT_RENDERED;
use crate::settle::scroll_settle::settle_step;
use crate::{ElementToken, PageSession, ScrollSite, scroll_into_view};

const MAX_TIME: Duration = Duration::from_secs(8);

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn scroll(
        &mut self,
        (tab, target): (&TabId, ResolvedTarget),
        scroll: &ScrollTo,
        deadline: Deadline,
        started: Instant,
    ) -> Result<ActionOutcome, Refusal> {
        let (id, page, token) = match target {
            ResolvedTarget::Page(id, page) => (id, page, None),
            ResolvedTarget::Element(element) => (element.id, element.page, Some(element.token)),
        };
        if let ScrollTo::Into(_) = scroll {
            let Some(token) = &token else { unreachable!() };
            self.begin_mirror_dispatch(tab, deadline).map_err(refusal)?;
            let before = self.connection.input_sends();
            return match scroll_into_view(self.connection, &page, token, deadline) {
                Ok(()) => Ok(standalone_outcome(
                    id,
                    self.version,
                    started.elapsed(),
                    true,
                    (
                        Some(Readback::Scroll {
                            moved_px: 0,
                            at_end: false,
                            site: "element".into(),
                        }),
                        None,
                    ),
                )),
                Err(error) if error.kind() == Some(NOT_RENDERED) => Err(refusal(error)),
                Err(error) => standalone_error(
                    id,
                    self.version,
                    started,
                    error,
                    self.connection.input_sends() != before,
                ),
            };
        }
        let site = token.as_ref().map_or(ScrollSite::Page, ScrollSite::Element);
        let (delta, step_loop) = match scroll {
            ScrollTo::By { dx, dy } => ((*dx, *dy), None),
            ScrollTo::Until { text, dx, dy } => ((*dx, *dy), Some(Some(text.as_str()))),
            ScrollTo::End { dx, dy } => ((*dx, *dy), Some(None)),
            ScrollTo::Into(_) => unreachable!(),
        };
        let loop_deadline = deadline.capped(MAX_TIME);
        let found = match step_loop.flatten() {
            Some(text) => {
                visible_text(self.connection, &page, site, text, loop_deadline).map_err(refusal)?
            }
            None => false,
        };
        let before = self.connection.input_sends();
        self.begin_mirror_dispatch(tab, deadline).map_err(refusal)?;
        let result = match step_loop {
            None if self.mirror_action => super::super::shared::wheel::wheel_step(
                self.connection,
                &page,
                site,
                delta,
                deadline,
            )
            .map(|(result, moved, fallback)| (result, moved, None, fallback)),
            None => settle_step(self.connection, &page, site, (delta, false), deadline)
                .map(|(result, moved)| (result, moved, None, false)),
            Some(until) => scroll_loop(
                self.connection,
                &page,
                site,
                (delta, until, found, self.mirror_action),
                loop_deadline,
            )
            .map(|(result, moved, head, fallback)| (result, moved, Some(head), fallback)),
        };
        let (result, moved, head, fallback) = match result {
            Ok(result) => result,
            Err(error) => {
                return standalone_error(
                    id,
                    self.version,
                    started,
                    error,
                    self.connection.input_sends() != before,
                );
            }
        };
        let readback = Readback::Scroll {
            moved_px: movement(moved),
            at_end: result.at_end,
            site: match (token.is_some(), fallback) {
                (true, false) => "element",
                (false, false) => "page",
                (true, true) => "element (page-script fallback)",
                (false, true) => "page (page-script fallback)",
            }
            .into(),
        };
        let mut outcome = standalone_outcome(
            id,
            self.version,
            started.elapsed(),
            !result.unwatched,
            (Some(readback), Some(LegacyReadback::Scroll(result))),
        );
        if let Some(report) = &mut outcome.legacy {
            report.scroll_head = head;
        }
        Ok(outcome)
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn resolve_block_id(
        &mut self,
        tab: &TabId,
        label: &str,
        deadline: Deadline,
    ) -> Result<NodeId, Refusal> {
        let look = self
            .read_model(tab, None, None, deadline)
            .map_err(refusal)?;
        let matches = matching_blocks(&look.model, label)
            .into_iter()
            .map(|block| (block, block.id))
            .collect();
        unique_block(matches, label, "")
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn scroll_block(
        &mut self,
        tab: &TabId,
        label: &str,
        deadline: Deadline,
    ) -> Result<(NodeId, PageSession, ElementToken), Refusal> {
        let look = self
            .read_model(tab, None, None, deadline)
            .map_err(refusal)?;
        let tokens: Vec<_> = matching_blocks(&look.model, label)
            .into_iter()
            .filter_map(|block| Some((block, self.tokens.get(tab)?.get(&block.id)?.clone())))
            .collect();
        let mut matches = Vec::new();
        for (block, token) in tokens {
            let page = self.attach(&token.target_id, deadline).map_err(refusal)?;
            if is_scrollable(
                self.connection,
                &page,
                ScrollSite::Element(&token),
                deadline,
            )
            .map_err(refusal)?
            {
                matches.push((block, (block.id, page, token)));
            }
        }
        unique_block(matches, label, "scrollable ")
    }
}

#[allow(clippy::result_large_err)]
fn unique_block<T>(mut matches: Vec<(&Block, T)>, label: &str, kind: &str) -> Result<T, Refusal> {
    match matches.len() {
        1 => Ok(matches.swap_remove(0).1),
        0 => Err(refusal(
            AppError::new(
                ErrorCode::ElementNotFound,
                format!("No {kind}block matches {label:?}"),
            )
            .with_details(json!({ "kind": "locate_not_found", "label": label })),
        )),
        _ => {
            let candidates: Vec<_> = matches
                .into_iter()
                .map(|(block, _)| BlockDetails {
                    id: block.id,
                    kind: block.kind.clone(),
                    label: label.into(),
                })
                .collect();
            let mut result = refusal(AppError::new(ErrorCode::AmbiguousTarget, format!("Several {kind}blocks match {label:?}"))
                    .with_details(json!({ "kind": "locate_ambiguous", "label": label, "count": candidates.len() })));
            set_block_candidates(&mut result, &candidates);
            Err(result)
        }
    }
}

fn matching_blocks<'a>(model: &'a PageModel, label: &str) -> Vec<&'a Block> {
    let mut matches = Vec::new();
    labeled_blocks(&model.body, label, &mut matches);
    labeled_blocks(&model.dialogs, label, &mut matches);
    matches
}

pub(in crate::engine) fn labeled_blocks<'a>(
    block: &'a Block,
    label: &str,
    matches: &mut Vec<&'a Block>,
) {
    if block.label.as_deref() == Some(label) {
        matches.push(block);
    }
    for item in &block.items {
        if let Item::Block(child) = item {
            labeled_blocks(child, label, matches);
        }
    }
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod tests;
