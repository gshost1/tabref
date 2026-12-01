use serde_json::{Value, json};
use tabref_core::{AppError, Deadline};

use crate::page::page_scroll::wait_frames;
use crate::page::scroll_site::SiteScript;
use crate::{CdpConnection, PageSession, ScrollOutcome, ScrollSite};

const GEOMETRY: &str = r"function(dx, dy, prepare) {
  const anchor = this.nodeType === 1 ? this : null;
  const doc = anchor ? anchor.ownerDocument : document;
  const win = doc.defaultView;
  const root = doc.scrollingElement;
  const left = el => dy > 0 ? el.scrollHeight - el.clientHeight - el.scrollTop
    : dy < 0 ? el.scrollTop
    : dx > 0 ? el.scrollWidth - el.clientWidth - el.scrollLeft : el.scrollLeft;
  const scrolls = el => el && el.nodeType === 1
    && ((dy && /^(auto|scroll|overlay)$/.test(win.getComputedStyle(el).overflowY)
      && el.scrollHeight > el.clientHeight)
      || (dx && /^(auto|scroll|overlay)$/.test(win.getComputedStyle(el).overflowX)
      && el.scrollWidth > el.clientWidth));
  const parent = el => el.parentElement || el.getRootNode().host;
  let target = anchor;
  if (!target && left(root) < 1) {
    target = doc.elementFromPoint(win.innerWidth / 2, win.innerHeight / 2);
    while (target && !scrolls(target)) target = parent(target);
    target ||= Array.from(doc.querySelectorAll('body *')).filter(scrolls)
      .sort((a,b) => b.clientHeight * b.clientWidth - a.clientHeight * a.clientWidth)[0];
  }
  while (target && !scrolls(target)) target = parent(target);
  target ||= root;
  const result = () => ({ left: left(target), position: dy ? target.scrollTop : target.scrollLeft });
  if (!prepare) return result();
  if (target !== root) target.scrollIntoView({block: 'nearest', inline: 'nearest', behavior: 'instant'});
  const rect = target === root ? {left: 0, top: 0, right: win.innerWidth, bottom: win.innerHeight}
    : target.getBoundingClientRect();
  const x0 = Math.max(0, rect.left), x1 = Math.min(win.innerWidth, rect.right);
  const y0 = Math.max(0, rect.top), y1 = Math.min(win.innerHeight, rect.bottom);
  const samples = [0.5, 0.05, 0.95, 0.25, 0.75];
  if (x0 < x1 && y0 < y1) for (const h of samples) for (const v of samples) {
    let x = x0 + h * (x1 - x0), y = y0 + v * (y1 - y0);
    let hit = doc.elementFromPoint(x, y);
    while (hit && hit.shadowRoot) {
      const inner = hit.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === hit) break;
      hit = inner;
    }
    while (hit && hit !== target && !scrolls(hit) && !/^(canvas|iframe|object|embed)$/.test(hit.localName)) {
      hit = parent(hit);
    }
    if (hit !== target) continue;
    let visible = true;
    for (let w = win; w.frameElement; w = w.parent) {
      const frame = w.frameElement, box = frame.getBoundingClientRect();
      x += box.left + frame.clientLeft;
      y += box.top + frame.clientTop;
      if (w.parent.document.elementFromPoint(x, y) !== frame) {
        visible = false;
        break;
      }
    }
    if (visible) return { ...result(), x, y };
  }
  return result();
}";

pub(in crate::engine) fn wheel_step(
    connection: &mut CdpConnection,
    page: &PageSession,
    site: ScrollSite<'_>,
    (dx, dy): (f64, f64),
    deadline: Deadline,
) -> Result<(ScrollOutcome, f64, bool), AppError> {
    let measure = |connection: &mut CdpConnection, prepare: bool| {
        site.call(
            connection,
            page,
            SiteScript {
                function: GEOMETRY,
                arguments: &[json!(dx), json!(dy), json!(prepare)],
                input: prepare && matches!(site, ScrollSite::Element(_)),
            },
            deadline,
        )
    };
    let before = measure(connection, true)?;
    let (Some(x), Some(y)) = (before["x"].as_f64(), before["y"].as_f64()) else {
        return crate::settle::scroll_settle::settle_step(
            connection,
            page,
            site,
            ((dx, dy), false),
            deadline,
        )
        .map(|(outcome, moved)| (outcome, moved, true));
    };
    connection.call_input(
        "Input.dispatchMouseEvent",
        json!({
            "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy,
        }),
        Some(&page.session_id),
        deadline,
    )?;
    let _ = wait_frames(connection, page, site, deadline)?;
    let after = measure(connection, false)?;
    let position = |value: &Value| value["position"].as_f64().unwrap_or_default();
    let moved = position(&after) - position(&before);
    Ok((
        ScrollOutcome {
            moved: moved != 0.0,
            at_end: after["left"].as_f64().unwrap_or_default() < 2.0,
            ..ScrollOutcome::default()
        },
        moved,
        false,
    ))
}
