use std::collections::BTreeMap;
use std::path::Path;

use tabref_core::contract::{
    ActOptions, Action, Block, Control, Event, Item, Look, NodeId, Refusal, Target,
};
use tabref_core::{AppError, ErrorCode};

use crate::commands::download_folder::download_cap;
use crate::commands::target_spec::TargetSpec;
use crate::daemon::caller_state::CallerState;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::v03::RefBook;
use crate::view::v03::reply::{
    ActionReply, Delta, DownloadDisplay, ErrorDisplay, ErrorText, NewTab, RefusalContext,
    action_json, display_refusal, error_json, refusal_text, render_action, render_error,
};

use super::engine_call::with_engine;
use super::report::{carry_error, encoded};
use super::see::resolve_ref;
use super::state::State;

pub(super) struct Call<'a> {
    pub(super) command: &'a str,
    pub(super) target: Target,
    pub(super) action: &'a Action,
    pub(super) options: ActOptions,
}

pub(super) fn run(
    session: &mut Session,
    state: &State,
    call: Call<'_>,
) -> Result<Outcome, AppError> {
    let Call {
        command,
        target,
        action,
        options,
    } = call;
    let tab = session.tab_id()?;
    let mut refs = state.refs(&tab);
    let caller = state.read(&tab)?;
    let cursor = caller.cursors.get(&tab);
    let deadline = session.deadline();
    let download_cap = download_cap(session);
    let target_id = if let Target::Id(id) = &target {
        Some(*id)
    } else {
        None
    };
    let (before, after, result, popup) = with_engine(session, |engine| {
        let before = engine.look(&tab, None, None, deadline)?;
        let result = engine.act(&tab, target, action.clone(), options, deadline);
        let since = cursor.map(|cursor| cursor.version);
        let after = engine.look(&tab, None, since, deadline)?;
        let last_popup = result.as_ref().ok().and_then(|outcome| {
            outcome.events.iter().rev().find_map(|event| match event {
                Event::TabOpened { tab, .. } => Some(tab),
                _ => None,
            })
        });
        let popup = if let Some(id) = last_popup {
            match engine.tabs()?.into_iter().find(|tab| &tab.id == id) {
                Some(info) => Some((info, engine.look(id, None, None, deadline)?)),
                None => None,
            }
        } else {
            None
        };
        Ok((before, after, result, popup))
    })?;
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(refusal) => {
            return Err(refused(
                &refusal,
                command,
                Some(action),
                target_id,
                &before,
                &after,
                &caller,
                &mut refs,
            ));
        }
    };
    let popup_caller = if let Some((info, _)) = &popup {
        session.use_tab(&info.id)?;
        Some(state.read(&info.id)?)
    } else {
        None
    };
    let downloads = downloads(&outcome.events, download_cap);
    let input = ActionReply {
        action,
        outcome: &outcome,
        look: &after,
        before: Some(&before.model),
        url_before: &before.model.url,
        cursor,
        since_cursor: after.since.as_ref(),
        notes: &caller.notes,
        new_tab: popup.as_ref().map(|(tab, look)| NewTab { tab, look }),
        downloads: &downloads,
    };
    let reply = render_action(&input, &mut refs);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let result = encoded(
        reply.text.trim_end_matches('\n').to_owned(),
        &action_json(command, &reply, &input, &refs),
    )?;
    if let Some((tab, after)) = reply.cursor {
        state.commit(&tab, popup_caller.as_ref().unwrap_or(&caller), after)?;
    }
    Ok(result)
}

pub(super) fn target(
    session: &mut Session,
    state: &State,
    spec: TargetSpec,
) -> Result<Target, AppError> {
    match spec {
        TargetSpec::Ref(reference) => {
            let tab = session.tab_id()?;
            resolve_ref(&state.refs(&tab), &tab, &reference).map(Target::Id)
        }
        TargetSpec::Find(locator) => Ok(Target::Locate(locator)),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn refused(
    refusal: &Refusal,
    command: &str,
    action: Option<&Action>,
    target_id: Option<NodeId>,
    before: &Look,
    after: &Look,
    caller: &CallerState,
    refs: &mut RefBook,
) -> AppError {
    let code = serde_json::to_value(refusal.code).unwrap_or_default();
    let code = code.as_str().unwrap_or("action_failed");
    let target = target_id.and_then(|id| {
        control(&before.model.body, id).or_else(|| control(&before.model.dialogs, id))
    });
    let fallback = ErrorText {
        message: refusal
            .details
            .get("message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("The action was not delivered")
            .to_owned(),
        hint: refusal
            .details
            .get("hint")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    };
    let mut context = RefusalContext {
        model: &after.model,
        target,
        refs,
        fallback: Some(&fallback),
    };
    let display = display_refusal(refusal, &mut context).unwrap_or_else(|| {
        let stale = refusal.code == tabref_core::contract::RefusalCode::StaleRef;
        let text = if stale {
            let reference = target_id
                .and_then(|id| context.refs.number(&context.model.tab, id))
                .map_or_else(|| "the target".to_owned(), |number| format!("e{number}"));
            ErrorText {
                message: format!("{reference} is gone"),
                hint: None,
            }
        } else {
            refusal_text(refusal, &context).unwrap_or_else(|| fallback.clone())
        };
        ErrorDisplay {
            code: code.to_owned(),
            text,
            details: serde_json::Value::Null,
            show_update: stale,
        }
        .with_engine_details(refusal.details.clone())
    });
    let delta = Delta {
        look: after,
        since: after.since.as_ref(),
        before: Some(&before.model),
        cursor: caller.cursors.get(&after.model.tab),
        receipt_target: None,
    };
    let reply = render_error(&display, &caller.notes, Some(delta), refs);
    let envelope = error_json(command, &reply, &display, action, target);
    let error = refusal
        .legacy
        .clone()
        .unwrap_or_else(|| AppError::new(ErrorCode::ActionFailed, &display.text.message));
    carry_error(error, &display, &reply.text, &envelope)
}

fn control(block: &Block, id: NodeId) -> Option<&Control> {
    block.items.iter().find_map(|item| match item {
        Item::Control(control) if control.id == id => Some(control),
        Item::Block(block) => control(block, id),
        _ => None,
    })
}

pub(super) fn downloads(events: &[Event], cap: u64) -> BTreeMap<String, DownloadDisplay> {
    events
        .iter()
        .filter_map(|event| {
            let Event::Download {
                id, state, path, ..
            } = event
            else {
                return None;
            };
            let filename = path
                .as_ref()
                .and_then(|path| Path::new(path).file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_owned());
            let cancel_reason = match state.as_str() {
                "canceled" | "cancelled" => Some("canceled by the browser".to_owned()),
                _ => None,
            };
            let legacy_line = (state == "too_large").then(|| {
                format!(
                    "download {filename} canceled (over {} MB)",
                    cap / (1024 * 1024)
                )
            });
            Some((
                id.clone(),
                DownloadDisplay {
                    filename,
                    cancel_reason,
                    legacy_line,
                },
            ))
        })
        .collect()
}
