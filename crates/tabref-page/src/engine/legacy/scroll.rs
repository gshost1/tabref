use std::time::{Duration, Instant};

use serde_json::json;
use tabref_cdp::is_timeout;
use tabref_core::contract::legacy::{LegacyReadback, LegacyScrollHead};
use tabref_core::contract::{
    ActionOutcome, Block, Item, NodeId, PageModel, Readback, Refusal, ScrollTo, TabId,
};
use tabref_core::{AppError, Deadline, ErrorCode};

use super::LegacyEngine;
use super::action_dispatch::{standalone_error, standalone_outcome};
use super::refusal_details::{BlockDetails, set_block_candidates};
use super::refusals::refusal;
use super::resolve::ResolvedTarget;
use crate::act::scroll::NOT_RENDERED;
use crate::page::scroll_site::SiteScript;
use crate::settle::scroll_settle::settle_step;
use crate::{ElementToken, PageSession, ScrollOutcome, ScrollSite, scroll_into_view};

const MAX_STEPS: usize = 60;
const MAX_TIME: Duration = Duration::from_secs(8);
const IS_SCROLLABLE: &str = r"function() {
  const style = this.ownerDocument.defaultView.getComputedStyle(this);
  return /(auto|scroll|overlay)/.test(style.overflowY + ' ' + style.overflowX)
    && (this.scrollHeight > this.clientHeight || this.scrollWidth > this.clientWidth);
}";

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn scroll(
        &mut self,
        target: ResolvedTarget,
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
                Err(mut error) if error.kind() == Some(NOT_RENDERED) => {
                    error.message = "The target has no rendered box to act on".into();
                    if let Some(details) = error
                        .details
                        .as_mut()
                        .and_then(serde_json::Value::as_object_mut)
                    {
                        details.remove("backend_node_id");
                    }
                    Err(refusal(error))
                }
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
        let result = match step_loop {
            None => settle_step(self.connection, &page, site, (delta, false), deadline)
                .map(|(result, moved)| (result, moved, None)),
            Some(until) => self
                .scroll_loop(&page, site, (delta, until, found), loop_deadline)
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

    fn scroll_loop(
        &mut self,
        page: &PageSession,
        site: ScrollSite<'_>,
        (delta, until, found): ((f64, f64), Option<&str>, bool),
        deadline: Deadline,
    ) -> Result<(ScrollOutcome, f64, LegacyScrollHead), AppError> {
        let mut total = ScrollOutcome::default();
        let mut moved = 0.0;
        let mut head = LegacyScrollHead {
            found,
            ..LegacyScrollHead::default()
        };
        while !head.found {
            if deadline.is_expired() || head.steps as usize == MAX_STEPS {
                head.capped = true;
                break;
            }
            let (next, moved_px) =
                match settle_step(self.connection, page, site, (delta, true), deadline) {
                    Ok(next) => next,
                    Err(error) if is_timeout(&error) && deadline.is_expired() => {
                        head.capped = true;
                        break;
                    }
                    Err(error) => return Err(scroll_error(error, head.steps != 0)),
                };
            head.steps += 1;
            moved += moved_px;
            let stopped = !next.moved
                && next.at_end
                && next.items == 0
                && !next.grew
                && !next.loading
                && !next.hidden
                && !next.unwatched;
            head.end_confirmed = stopped && next.watched && next.aged_out_requests == 0;
            total = ScrollOutcome {
                first: total.first.or(next.first.clone()),
                last: next.last.clone().or(total.last),
                items: total.items + next.items,
                moved: total.moved || next.moved,
                ..next
            };
            if let Some(text) = until
                && !deadline.is_expired()
            {
                match visible_text(self.connection, page, site, text, deadline) {
                    Ok(found) => head.found = found,
                    Err(error) => return Err(scroll_error(error, true)),
                }
            }
            if !head.found && deadline.is_expired() {
                head.capped = true;
                head.end_confirmed = false;
                break;
            }
            if stopped {
                break;
            }
        }
        Ok((total, moved, head))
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
            let exact = ScrollSite::Element(&token)
                .call(
                    self.connection,
                    &page,
                    SiteScript {
                        function: IS_SCROLLABLE,
                        arguments: &[],
                        input: false,
                    },
                    deadline,
                )
                .map_err(refusal)?;
            if exact.as_bool() == Some(true) {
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

fn visible_text(
    connection: &mut crate::CdpConnection,
    page: &PageSession,
    site: ScrollSite<'_>,
    text: &str,
    deadline: Deadline,
) -> Result<bool, AppError> {
    match site.contains_visible_text(connection, page, text, deadline) {
        Err(error) if deadline.is_expired() && is_timeout(&error) => Ok(false),
        result => result,
    }
}

fn matching_blocks<'a>(model: &'a PageModel, label: &str) -> Vec<&'a Block> {
    let mut matches = Vec::new();
    labeled_blocks(&model.body, label, &mut matches);
    labeled_blocks(&model.dialogs, label, &mut matches);
    matches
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

#[allow(clippy::cast_possible_truncation)]
fn movement(moved: f64) -> i32 {
    moved.round() as i32
}

fn scroll_error(error: AppError, prior_steps: bool) -> AppError {
    if prior_steps && error.disposition == tabref_core::DeliverySemantics::NotDelivered {
        error.with_disposition(tabref_core::DeliverySemantics::uncertain())
    } else {
        error
    }
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod tests;
