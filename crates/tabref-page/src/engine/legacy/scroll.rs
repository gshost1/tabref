use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActionOutcome, Block, Item, NodeId, Readback, Refusal, ScrollTo, TabId, Target,
};
use tabref_core::{AppError, Deadline, ErrorCode};

use super::super::shared::outcomes::{standalone_error, standalone_outcome};
use super::super::shared::refusals::{refusal, target_kind};
use super::super::shared::scroll::{is_scrollable, movement, scroll_loop, visible_text};
use super::LegacyEngine;
use super::id::hash;
use super::refusal_details::{BlockDetails, ResolutionDetails, set_block_candidates};
use crate::settle::scroll_settle::settle_step;
use crate::{ElementToken, LocateIntent, PageSession, ScrollSite, scroll_into_view};

const MAX_TIME: Duration = Duration::from_secs(8);

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn scroll(
        &mut self,
        tab: &TabId,
        target: Target,
        scroll: &ScrollTo,
        deadline: Deadline,
        details: &mut ResolutionDetails,
    ) -> Result<ActionOutcome, Refusal> {
        let started = Instant::now();
        if matches!(target, Target::Css(_)) {
            return Err(refusal(target_kind()));
        }
        let block = match &target {
            Target::Block(label) => Some(self.scroll_block(tab, label, deadline)?),
            _ => None,
        };
        if let ScrollTo::Into(id) = scroll {
            let to = self
                .resolve(
                    tab,
                    Target::Id(*id),
                    LocateIntent::Click,
                    deadline,
                    Some(details),
                )
                .map_err(refusal)?;
            let before = self.connection.input_sends();
            return match scroll_into_view(self.connection, &to.page, &to.token, deadline) {
                Ok(()) => Ok(standalone_outcome(
                    *id,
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
                    *id,
                    self.version,
                    started,
                    error,
                    self.connection.input_sends() != before,
                ),
            };
        }
        let (id, page, token) = match target {
            Target::Page => (
                hash(tab),
                self.attach(tab, deadline).map_err(refusal)?,
                None,
            ),
            Target::Block(_) => {
                let (id, page, token) = block.ok_or_else(|| refusal(target_kind()))?;
                (id, page, Some(token))
            }
            _ => {
                let resolved = self
                    .resolve(tab, target, LocateIntent::Click, deadline, Some(details))
                    .map_err(refusal)?;
                (resolved.id, resolved.page, Some(resolved.token))
            }
        };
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
        if self.mirror_action {
            self.connection.poll_pending(deadline).map_err(refusal)?;
            self.mirror_dispatch =
                Some((Instant::now(), self.connection.take_observed_events(tab).0));
        }
        let result = match step_loop {
            None if self.mirror_action => super::super::shared::wheel::wheel_step(
                self.connection,
                &page,
                site,
                delta,
                deadline,
            )
            .map(|(result, moved)| (result, moved, None)),
            None => settle_step(self.connection, &page, site, (delta, false), deadline)
                .map(|(result, moved)| (result, moved, None)),
            Some(until) => scroll_loop(
                self.connection,
                &page,
                site,
                (delta, until, found, self.mirror_action),
                loop_deadline,
            )
            .map(|(result, moved, head)| (result, moved, Some(head))),
        };
        let (result, moved, head) = match result {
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
            site: if token.is_some() { "element" } else { "page" }.into(),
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
    fn scroll_block(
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

fn labeled_blocks<'a>(block: &'a Block, label: &str, matches: &mut Vec<&'a Block>) {
    if block.label.as_deref() == Some(label) {
        matches.push(block);
    }
    for item in &block.items {
        if let Item::Block(child) = item {
            labeled_blocks(child, label, matches);
        }
    }
}
