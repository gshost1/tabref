use std::time::{Duration, Instant};

use serde_json::json;
use tabref_cdp::is_timeout;
use tabref_core::contract::legacy::{LegacyReadback, LegacyScrollHead};
use tabref_core::contract::{
    ActionOutcome, Block, Item, NodeId, Readback, Refusal, ScrollTo, TabId, Target,
};
use tabref_core::{AppError, Deadline, ErrorCode};

use super::LegacyEngine;
use super::action_dispatch::{standalone_error, standalone_outcome};
use super::id::hash;
use super::refusal_details::{BlockDetails, ResolutionDetails, set_block_candidates};
use super::refusals::{refusal, target_kind};
use crate::page::scroll_site::SiteScript;
use crate::settle::scroll_settle::settle_step;
use crate::{ElementToken, LocateIntent, PageSession, ScrollOutcome, ScrollSite, scroll_into_view};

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
            let before = self.connection.input_sends();
            let (next, moved_px) =
                match settle_step(self.connection, page, site, (delta, true), deadline) {
                    Ok(next) => next,
                    Err(error)
                        if deadline.is_expired()
                            && is_timeout(&error)
                            && self.connection.input_sends() == before =>
                    {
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
            if stopped {
                break;
            }
        }
        Ok((total, moved, head))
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
