use tabref_cdp::is_timeout;
use tabref_core::contract::legacy::LegacyScrollHead;
use tabref_core::{AppError, Deadline};

use crate::page::scroll_site::SiteScript;
use crate::settle::scroll_settle::settle_step;
use crate::{CdpConnection, PageSession, ScrollOutcome, ScrollSite};

const MAX_STEPS: usize = 60;
const IS_SCROLLABLE: &str = r"function() {
  const style = this.ownerDocument.defaultView.getComputedStyle(this);
  return /(auto|scroll|overlay)/.test(style.overflowY + ' ' + style.overflowX)
    && (this.scrollHeight > this.clientHeight || this.scrollWidth > this.clientWidth);
}";

pub(in crate::engine) fn is_scrollable(
    connection: &mut CdpConnection,
    page: &PageSession,
    site: ScrollSite<'_>,
    deadline: Deadline,
) -> Result<bool, AppError> {
    let exact = site.call(
        connection,
        page,
        SiteScript {
            function: IS_SCROLLABLE,
            arguments: &[],
            input: false,
        },
        deadline,
    )?;
    Ok(exact.as_bool() == Some(true))
}

pub(in crate::engine) fn scroll_loop(
    connection: &mut CdpConnection,
    page: &PageSession,
    site: ScrollSite<'_>,
    (delta, until, found, trusted): ((f64, f64), Option<&str>, bool, bool),
    deadline: Deadline,
) -> Result<(ScrollOutcome, f64, LegacyScrollHead, bool), AppError> {
    let mut total = ScrollOutcome::default();
    let mut moved = 0.0;
    let mut script_fallback = false;
    let mut head = LegacyScrollHead {
        found,
        ..LegacyScrollHead::default()
    };
    while !head.found {
        if deadline.is_expired() || head.steps as usize == MAX_STEPS {
            head.capped = true;
            break;
        }
        let before = connection.input_sends();
        let step = if trusted {
            super::wheel::wheel_step(connection, page, site, delta, deadline)
        } else {
            settle_step(connection, page, site, (delta, true), deadline)
                .map(|(outcome, moved)| (outcome, moved, false))
        };
        let (next, moved_px, fallback) = match step {
            Ok(next) => next,
            Err(error)
                if deadline.is_expired()
                    && is_timeout(&error)
                    && (!trusted || connection.input_sends() == before) =>
            {
                head.capped = true;
                break;
            }
            Err(error) => return Err(scroll_error(error, head.steps != 0)),
        };
        head.steps += 1;
        script_fallback |= fallback;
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
            match visible_text(connection, page, site, text, deadline) {
                Ok(found) => head.found = found,
                Err(error) => return Err(scroll_error(error, true)),
            }
        }
        if !stopped && !head.found && deadline.is_expired() {
            head.capped = true;
            head.end_confirmed = false;
            break;
        }
        if stopped {
            break;
        }
    }
    Ok((total, moved, head, script_fallback))
}

pub(in crate::engine) fn visible_text(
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

#[allow(clippy::cast_possible_truncation)]
pub(in crate::engine) fn movement(moved: f64) -> i32 {
    moved.round() as i32
}

fn scroll_error(error: AppError, prior_steps: bool) -> AppError {
    if prior_steps && error.disposition == tabref_core::DeliverySemantics::NotDelivered {
        error.with_disposition(tabref_core::DeliverySemantics::uncertain())
    } else {
        error
    }
}
