use tabref_core::contract::Action;
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::{AppError, Deadline};

use super::outcomes::checked_report;
use crate::{
    CdpConnection, ElementToken, PageSession, append_text, click_times, fill, hover, press_key,
    set_checked,
};

pub(in crate::engine) fn dispatch(
    connection: &mut CdpConnection,
    (page, token): (&PageSession, &ElementToken),
    action: Action,
    (report, trusted): (&mut LegacyReport, bool),
    deadline: Deadline,
) -> Result<Option<LegacyReadback>, AppError> {
    match action {
        Action::Click { count } => {
            let point = click_times(connection, page, token, u32::from(count), deadline)?;
            report.point = Some((point.x, point.y));
            Ok(None)
        }
        Action::Fill { text } => fill(connection, page, token, &text, deadline)
            .map(|result| Some(LegacyReadback::Fill(result))),
        Action::Type { text } | Action::Append { text } => {
            append_text(connection, page, token, &text, deadline)
                .map(|result| Some(LegacyReadback::Append(result)))
        }
        Action::Select { option } => {
            crate::act::select_option::select(connection, page, token, (&option, trusted), deadline)
                .map(|result| Some(LegacyReadback::Select(result)))
        }
        Action::SetChecked(checked) => {
            let state = set_checked(connection, page, token, checked, deadline)?;
            report.checked = Some(checked_report(state, false));
            Ok(None)
        }
        Action::Hover => {
            let point = hover(connection, page, token, deadline)?;
            report.point = Some((point.x, point.y));
            Ok(None)
        }
        Action::Press { key, .. } => press_key(connection, page, &key, deadline).map(|_| None),
        _ => unreachable!(),
    }
}
