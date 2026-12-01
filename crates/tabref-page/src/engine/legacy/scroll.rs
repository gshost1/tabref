use std::time::{Duration, Instant};

use serde_json::json;
use tabref_cdp::is_timeout;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActionOutcome, Block, Item, NodeId, Readback, Refusal, ScrollTo, TabId, Target,
};
use tabref_core::{AppError, Deadline, ErrorCode};

use super::LegacyEngine;
use super::action_dispatch::{standalone_error, standalone_outcome};
use super::id::hash;
use super::refusals::{refusal, target_kind};
use crate::page::scroll_site::SiteScript;
use crate::{
    ElementToken, LocateIntent, PageSession, ScrollOutcome, ScrollSite, scroll_and_settle,
    scroll_into_view,
};

const MAX_STEPS: usize = 60;
const MAX_TIME: Duration = Duration::from_secs(8);
const SCROLL_POSITION: &str = r"function(dx, dy, exact) {
  const anchor = this.nodeType === 1 ? this : null;
  const doc = anchor ? anchor.ownerDocument : document;
  const win = doc.defaultView;
  const root = doc.scrollingElement || doc.documentElement;
  const scrolls = el => {
    if (!el || el.nodeType !== 1) return false;
    const style = win.getComputedStyle(el);
    return /(auto|scroll|overlay)/.test(style.overflowY + ' ' + style.overflowX)
      && (el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth);
  };
  if (exact) return scrolls(anchor);
  const parent = el => el.parentElement || (el.getRootNode() || {}).host;
  const left = dy > 0 ? root.scrollHeight - root.clientHeight - root.scrollTop
    : dy < 0 ? root.scrollTop
    : dx > 0 ? root.scrollWidth - root.clientWidth - root.scrollLeft : root.scrollLeft;
  let target = anchor;
  if (target || left < 1) {
    target = target || doc.elementFromPoint(win.innerWidth / 2, win.innerHeight / 2);
    while (target && !scrolls(target)) target = parent(target);
    if (!target && !anchor) {
      target = Array.from(doc.querySelectorAll('body *')).filter(scrolls)
        .sort((a, b) => b.clientHeight * b.clientWidth - a.clientHeight * a.clientWidth)[0];
    }
  }
  target = target || root;
  return dy ? target.scrollTop : target.scrollLeft;
}";

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err)]
    pub(super) fn scroll(
        &mut self,
        tab: &TabId,
        target: Target,
        scroll: &ScrollTo,
        deadline: Deadline,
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
                .resolve(tab, Target::Id(*id), LocateIntent::Click, deadline)
                .map_err(refusal)?;
            let site = ScrollSite::Element(&to.token);
            let delta = (0.0, 1.0);
            let before = self.scroll_position(&to.page, site, delta, deadline);
            return match scroll_into_view(self.connection, &to.page, &to.token, deadline) {
                Ok(()) => {
                    let moved_px = movement(
                        before,
                        self.scroll_position(&to.page, site, delta, deadline),
                    );
                    Ok(standalone_outcome(
                        *id,
                        self.version,
                        started.elapsed(),
                        true,
                        (
                            Some(Readback::Scroll {
                                moved_px,
                                at_end: false,
                                site: "element".into(),
                            }),
                            None,
                        ),
                    ))
                }
                Err(error) => standalone_error(*id, self.version, started, error),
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
                    .resolve(tab, target, LocateIntent::Click, deadline)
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
        let before = self.scroll_position(&page, site, delta, deadline);
        let result = match step_loop {
            None => scroll_and_settle(self.connection, &page, site, delta, deadline),
            Some(until) => self.scroll_loop(&page, site, (delta, until), deadline.capped(MAX_TIME)),
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => return standalone_error(id, self.version, started, error),
        };
        let after = self.scroll_position(&page, site, delta, deadline);
        let readback = Readback::Scroll {
            moved_px: if result.moved {
                movement(before, after)
            } else {
                0
            },
            at_end: result.at_end,
            site: if token.is_some() { "element" } else { "page" }.into(),
        };
        Ok(standalone_outcome(
            id,
            self.version,
            started.elapsed(),
            !result.unwatched,
            (Some(readback), Some(LegacyReadback::Scroll(result))),
        ))
    }

    fn scroll_loop(
        &mut self,
        page: &PageSession,
        site: ScrollSite<'_>,
        (delta, until): ((f64, f64), Option<&str>),
        deadline: Deadline,
    ) -> Result<ScrollOutcome, AppError> {
        let mut total = ScrollOutcome::default();
        for _ in 0..MAX_STEPS {
            if deadline.is_expired() {
                break;
            }
            if let Some(text) = until {
                match site.contains_visible_text(self.connection, page, text, deadline) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(error) if deadline.is_expired() && is_timeout(&error) => break,
                    Err(error) => return Err(scroll_error(error, total.moved)),
                }
            }
            let next = match site.scroll_loop_step(self.connection, page, delta, deadline) {
                Ok(next) => next,
                Err(error) if deadline.is_expired() && is_timeout(&error) => break,
                Err(error) => return Err(scroll_error(error, total.moved)),
            };
            let stopped = !next.moved
                && next.at_end
                && next.items == 0
                && !next.grew
                && !next.loading
                && !next.hidden
                && !next.unwatched;
            total = ScrollOutcome {
                first: total.first.or(next.first.clone()),
                last: next.last.clone().or(total.last),
                items: total.items + next.items,
                moved: total.moved || next.moved,
                ..next
            };
            if stopped {
                if let Some(text) = until
                    && !deadline.is_expired()
                {
                    match site.contains_visible_text(self.connection, page, text, deadline) {
                        Ok(_) => {}
                        Err(error) if deadline.is_expired() && is_timeout(&error) => {}
                        Err(error) => return Err(scroll_error(error, total.moved)),
                    }
                }
                break;
            }
        }
        Ok(total)
    }

    fn scroll_position(
        &mut self,
        page: &PageSession,
        site: ScrollSite<'_>,
        (dx, dy): (f64, f64),
        deadline: Deadline,
    ) -> Option<f64> {
        site.call(
            self.connection,
            page,
            SiteScript {
                function: SCROLL_POSITION,
                arguments: &[json!(dx), json!(dy), json!(false)],
            },
            deadline,
        )
        .ok()?
        .as_f64()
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
        let mut ids = Vec::new();
        labeled_blocks(&look.model.body, label, &mut ids);
        labeled_blocks(&look.model.dialogs, label, &mut ids);
        let tokens: Vec<_> = ids
            .into_iter()
            .filter_map(|id| Some((id, self.tokens.get(tab)?.get(&id)?.clone())))
            .collect();
        let mut matches = Vec::new();
        for (id, token) in tokens {
            let page = self.attach(&token.target_id, deadline).map_err(refusal)?;
            let exact = ScrollSite::Element(&token)
                .call(
                    self.connection,
                    &page,
                    SiteScript {
                        function: SCROLL_POSITION,
                        arguments: &[json!(0), json!(0), json!(true)],
                    },
                    deadline,
                )
                .map_err(refusal)?;
            if exact.as_bool() == Some(true) {
                matches.push((id, page, token));
            }
        }
        match matches.len() {
            1 => matches.pop().ok_or_else(|| refusal(target_kind())),
            0 => Err(refusal(
                AppError::new(
                    ErrorCode::ElementNotFound,
                    format!("No scrollable block matches {label:?}"),
                )
                .with_details(json!({ "kind": "locate_not_found", "label": label })),
            )),
            _ => {
                let candidates: Vec<_> = matches.into_iter().map(|(id, _, _)| id).collect();
                let mut result = refusal(AppError::new(ErrorCode::AmbiguousTarget, format!("Several scrollable blocks match {label:?}"))
                    .with_details(json!({ "kind": "locate_ambiguous", "label": label, "count": candidates.len() })));
                result.candidates = candidates;
                Err(result)
            }
        }
    }
}

fn labeled_blocks(block: &Block, label: &str, matches: &mut Vec<NodeId>) {
    if block.label.as_deref() == Some(label) {
        matches.push(block.id);
    }
    for item in &block.items {
        if let Item::Block(child) = item {
            labeled_blocks(child, label, matches);
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn movement(before: Option<f64>, after: Option<f64>) -> i32 {
    before
        .zip(after)
        .map_or(0, |(before, after)| (after - before).round() as i32)
}

fn scroll_error(error: AppError, moved: bool) -> AppError {
    if moved {
        error.with_disposition(tabref_core::DeliverySemantics::delivered_unverified())
    } else {
        error
    }
}
