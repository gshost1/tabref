use serde_json::{Value, json};
use tabref_core::{AppError, Deadline, ErrorCode};

use crate::page::page_scroll::wait_frames;
use crate::page::scroll_site::SiteScript;
use crate::{CdpConnection, PageSession, ScrollOutcome, ScrollSite};

const GEOMETRY: &str = r"function(dx, dy) {
  const anchor = this.nodeType === 1 ? this : null;
  const doc = anchor ? anchor.ownerDocument : document;
  const win = doc.defaultView;
  const root = doc.scrollingElement;
  const left = el => dy > 0 ? el.scrollHeight - el.clientHeight - el.scrollTop
    : dy < 0 ? el.scrollTop
    : dx > 0 ? el.scrollWidth - el.clientWidth - el.scrollLeft : el.scrollLeft;
  const scrolls = el => el && el.nodeType === 1
    && /(auto|scroll|overlay)/.test(win.getComputedStyle(el).overflow)
    && (el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth);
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
  const rect = target === root ? {left: 0, top: 0, right: win.innerWidth, bottom: win.innerHeight}
    : target.getBoundingClientRect();
  let x = (Math.max(0, rect.left) + Math.min(win.innerWidth, rect.right)) / 2;
  let y = (Math.max(0, rect.top) + Math.min(win.innerHeight, rect.bottom)) / 2;
  for (let w = win; w.frameElement; w = w.parent) {
    const frame = w.frameElement, box = frame.getBoundingClientRect();
    x += box.left + frame.clientLeft;
    y += box.top + frame.clientTop;
  }
  return { x, y, left: left(target), position: dy ? target.scrollTop : target.scrollLeft };
}";

pub(in crate::engine) fn wheel_step(
    connection: &mut CdpConnection,
    page: &PageSession,
    site: ScrollSite<'_>,
    (dx, dy): (f64, f64),
    deadline: Deadline,
) -> Result<(ScrollOutcome, f64), AppError> {
    let measure = |connection: &mut CdpConnection| {
        site.call(
            connection,
            page,
            SiteScript {
                function: GEOMETRY,
                arguments: &[json!(dx), json!(dy)],
                input: false,
            },
            deadline,
        )
    };
    let before = measure(connection)?;
    let coordinate = |key: &str| {
        before[key].as_f64().ok_or_else(|| {
            AppError::new(
                ErrorCode::ActionFailed,
                "Could not locate the scroll viewport",
            )
        })
    };
    connection.call_input("Input.dispatchMouseEvent", json!({
        "type": "mouseWheel", "x": coordinate("x")?, "y": coordinate("y")?, "deltaX": dx, "deltaY": dy,
    }), Some(&page.session_id), deadline)?;
    let _ = wait_frames(connection, page, site, deadline)?;
    let after = measure(connection)?;
    let position = |value: &Value| value["position"].as_f64().unwrap_or_default();
    let moved = position(&after) - position(&before);
    Ok((
        ScrollOutcome {
            moved: moved != 0.0,
            at_end: after["left"].as_f64().unwrap_or_default() < 2.0,
            ..ScrollOutcome::default()
        },
        moved,
    ))
}
