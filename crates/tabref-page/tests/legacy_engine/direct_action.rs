use tabref_cdp::{CdpConnection, PageSession};
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::contract::{Action, ScrollTo};
use tabref_page::{
    ElementToken, FocusTarget, ScrollSite, WatchedAction, click_times, fill, focus, press_key,
    scroll_and_settle, select_option, upload_files,
};

use super::common::deadline;

pub(super) fn direct_action(
    connection: &mut CdpConnection,
    page: &PageSession,
    token: &ElementToken,
    action: &Action,
) -> LegacyReport {
    let dl = deadline();
    let mut report = LegacyReport::default();
    let watched = match action {
        Action::Upload { .. } | Action::Scroll(_) => None,
        Action::Press { .. } => {
            let target = FocusTarget {
                token: token.clone(),
                in_page: false,
            };
            focus(connection, page, &target, dl).unwrap();
            Some(WatchedAction::start(connection, page, dl).unwrap())
        }
        _ => Some(WatchedAction::start(connection, page, dl).unwrap()),
    };
    report.readback = match action {
        Action::Upload { files } => Some(LegacyReadback::Upload(
            upload_files(connection, page, token, files, dl).unwrap(),
        )),
        Action::Scroll(ScrollTo::By { dx, dy }) => {
            let site = ScrollSite::Element(token);
            let result = scroll_and_settle(connection, page, site, (*dx, *dy), dl).unwrap();
            Some(LegacyReadback::Scroll(result))
        }
        Action::Click { count } => {
            let point = click_times(connection, page, token, u32::from(*count), dl).unwrap();
            report.point = Some((point.x, point.y));
            None
        }
        Action::Fill { text } => Some(LegacyReadback::Fill(
            fill(connection, page, token, text, dl).unwrap(),
        )),
        Action::Select { option } => Some(LegacyReadback::Select(
            select_option(connection, page, token, option, dl).unwrap(),
        )),
        Action::Press { key, .. } => {
            press_key(connection, page, key, dl).unwrap();
            None
        }
        _ => unreachable!(),
    };
    if let Some(watched) = watched {
        report.url_before.clone_from(&watched.mark.url);
        let (settle, page) = watched.finish(connection, dl).unwrap();
        report.settle = settle;
        report.page = page;
    }
    report
}
