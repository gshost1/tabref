use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActionOutcome, Block, Item, NodeId, Readback, Refusal, ScrollTo, TabId,
};
use tabref_core::{AppError, Deadline, ErrorCode};

use super::super::shared::outcomes::{standalone_error, standalone_outcome};
use super::super::shared::refusals::{refusal, target_kind};
use super::super::shared::scroll::{is_scrollable, movement, scroll_loop, visible_text};
use super::LegacyEngine;
use super::refusal_details::{BlockDetails, set_block_candidates};
use super::resolve::ResolvedTarget;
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
    pub(super) fn scroll_block(
        &mut self,
        tab: &TabId,
        label: &str,
        deadline: Deadline,
    ) -> Result<(NodeId, PageSession, ElementToken), Refusal> {
        let look = self
            .read_model(tab, None, None, deadline)
            .map_err(refusal)?;
        let mut blocks = Vec::new();
        labeled_blocks(&look.model.body, label, &mut blocks);
        labeled_blocks(&look.model.dialogs, label, &mut blocks);
        let tokens: Vec<_> = blocks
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
                matches.push((block, page, token));
            }
        }
        match matches.len() {
            1 => matches
                .pop()
                .map(|(block, page, token)| (block.id, page, token))
                .ok_or_else(|| refusal(target_kind())),
            0 => Err(refusal(
                AppError::new(
                    ErrorCode::ElementNotFound,
                    format!("No scrollable block matches {label:?}"),
                )
                .with_details(json!({ "kind": "locate_not_found", "label": label })),
            )),
            _ => {
                let candidates: Vec<_> = matches
                    .into_iter()
                    .map(|(block, _, _)| BlockDetails {
                        id: block.id,
                        kind: block.kind.clone(),
                        label: label.into(),
                    })
                    .collect();
                let mut result = refusal(AppError::new(ErrorCode::AmbiguousTarget, format!("Several scrollable blocks match {label:?}"))
                    .with_details(json!({ "kind": "locate_ambiguous", "label": label, "count": candidates.len() })));
                set_block_candidates(&mut result, &candidates);
                Err(result)
            }
        }
    }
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
