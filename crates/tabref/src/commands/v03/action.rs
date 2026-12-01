use std::collections::BTreeMap;
use std::path::Path;

use tabref_core::contract::{
    ActOptions, Action, Block, Control, Deadline, Engine, Event, Item, Locator, Look, NodeId,
    Refusal, RefusalCode, ScrollTo, Since, TabId, TabInfo, Target,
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
    action_json, display_target_refusal, error_json, refusal_details, refusal_text, render_action,
    render_action_without_view, render_error,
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
    let tab_count_before = super::tabs::ensure_saved_order(session, &tab)?;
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
        let cursor_before = engine.events_since(&tab, 0).map_or(0, |slice| slice.cursor);
        let mut result = if matches!(action, Action::Scroll(scroll) if !matches!(scroll, ScrollTo::Into(_)))
        {
            scroll_action(
                engine,
                &tab,
                Call {
                    command,
                    target,
                    action,
                    options,
                },
                deadline,
            )
        } else {
            engine.act(&tab, target, action.clone(), options, deadline)
        };
        let since = cursor.map(|cursor| cursor.version);
        let after = engine.look(&tab, None, since, deadline);
        if let Ok(outcome) = &mut result
            && !outcome
                .events
                .iter()
                .any(|event| matches!(event, Event::TabOpened { .. }))
            && let Ok(slice) = engine.events_since(&tab, cursor_before)
        {
            outcome.events.extend(
                slice
                    .events
                    .into_iter()
                    .filter(|event| matches!(event, Event::TabOpened { .. })),
            );
        }
        let last_popup = result.as_ref().ok().and_then(|outcome| {
            outcome.events.iter().rev().find_map(|event| match event {
                Event::TabOpened { tab, .. } => Some(tab),
                _ => None,
            })
        });
        let popup = last_popup.and_then(|id| {
            let info = engine
                .tabs(deadline)
                .ok()
                .and_then(|tabs| tabs.into_iter().find(|tab| &tab.id == id));
            let look = engine.look(id, None, None, deadline).ok()?;
            let info = info.unwrap_or_else(|| TabInfo {
                id: id.clone(),
                index: tab_count_before,
                title: look.model.title.clone(),
                url: look.model.url.clone(),
            });
            Some((info, look))
        });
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
                after.as_ref().unwrap_or(&before),
                &caller,
                &mut refs,
            ));
        }
    };
    let order = outcome
        .events
        .iter()
        .any(|event| matches!(event, Event::TabOpened { .. }))
        .then(|| session.tabs());
    let closed = after
        .as_ref()
        .is_err_and(|error| error.kind() == Some("cdp_target_gone"));
    if closed {
        session.forget_tab();
    }
    let popup = popup.and_then(|(info, look)| {
        let info = match order {
            Some(order) => super::tabs::number_popup(info, order),
            None => info,
        };
        session.use_tab(&info.id).ok()?;
        Some((info, look))
    });
    let popup_caller = popup
        .as_ref()
        .and_then(|(info, _)| state.read(&info.id).ok());
    let look = after.as_ref().unwrap_or(&before);
    let downloads = downloads(&outcome.events, download_cap);
    let input = ActionReply {
        action,
        outcome: &outcome,
        look,
        before: Some(&before.model),
        url_before: &before.model.url,
        cursor: if after.is_ok() { cursor } else { None },
        since_cursor: look.since.as_ref(),
        notes: &caller.notes,
        new_tab: popup.as_ref().map(|(tab, look)| NewTab { tab, look }),
        downloads: &downloads,
    };
    let reply = if after.is_ok() {
        render_action(&input, &mut refs)
    } else {
        render_action_without_view(&input, &mut refs, closed)
    };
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

#[allow(clippy::result_large_err)]
fn scroll_action(
    engine: &mut dyn Engine,
    tab: &TabId,
    call: Call<'_>,
    deadline: Deadline,
) -> Result<tabref_core::contract::ActionOutcome, Refusal> {
    let Call {
        target,
        action,
        options,
        ..
    } = call;
    let label = match &target {
        Target::Block(label) => Some(label.as_str()),
        Target::Locate(locator)
            if locator.role.is_none() && locator.nth.is_none() && locator.scope.is_none() =>
        {
            locator.name.as_deref()
        }
        _ => None,
    };
    let Some(label) = label else {
        return engine.act(tab, target, action.clone(), options, deadline);
    };
    let block = Target::Block(label.to_owned());
    match engine.resolve(tab, &block, None, deadline) {
        Ok(_) => engine.act(tab, block, action.clone(), options, deadline),
        Err(missing) if missing.code == RefusalCode::LocateNotFound => {
            if !matches!(target, Target::Block(_)) {
                return engine.act(tab, target, action.clone(), options, deadline);
            }
            let target = Target::Locate(Locator {
                name: Some(label.to_owned()),
                ..Locator::default()
            });
            engine
                .act(tab, target, action.clone(), options, deadline)
                .map_err(|refusal| {
                    if refusal.code == RefusalCode::LocateNotFound {
                        missing
                    } else {
                        refusal
                    }
                })
        }
        Err(refusal) => Err(refusal),
    }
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

pub(super) fn target_arg(text: &str) -> Result<TargetSpec, AppError> {
    if super::see::ref_like(text.trim()) {
        Ok(TargetSpec::Ref(text.trim().to_owned()))
    } else {
        TargetSpec::from_arg(text)
    }
}

pub(super) fn target_words(words: &[tabref_page::Word]) -> Result<TargetSpec, AppError> {
    if let [word] = words
        && !word.quoted
        && super::see::ref_like(&word.text)
    {
        Ok(TargetSpec::Ref(word.text.clone()))
    } else {
        TargetSpec::from_words(words)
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
    let display_id =
        target_id.or_else(|| refusal.details.pointer("/target/id")?.as_u64().map(NodeId));
    let target = display_id.and_then(|id| {
        control(&before.model.body, id)
            .or_else(|| control(&before.model.dialogs, id))
            .or_else(|| control(&after.model.body, id))
            .or_else(|| control(&after.model.dialogs, id))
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
    let target_is_ref = target_id.is_some();
    let display =
        display_target_refusal(refusal, &mut context, target_is_ref).unwrap_or_else(|| {
            if refusal.code == RefusalCode::StaleRef
                || (target_is_ref && refusal.code == RefusalCode::CdpNodeGone)
            {
                let reference = target_id
                    .and_then(|id| context.refs.number(&context.model.tab, id))
                    .map_or_else(|| "the target".to_owned(), |number| format!("e{number}"));
                return super::see::stale_display(code, &reference, context.refs)
                    .with_engine_details(refusal_details(refusal, &context, target_is_ref));
            }
            ErrorDisplay {
                code: code.to_owned(),
                text: refusal_text(refusal, &context, target_is_ref)
                    .unwrap_or_else(|| fallback.clone()),
                details: serde_json::Value::Null,
                show_update: false,
            }
            .with_engine_details(refusal_details(refusal, &context, target_is_ref))
        });
    let cursor = caller.cursors.get(&after.model.tab);
    let delta = Delta {
        look: after,
        since: after.since.as_ref().or(cursor.map(|_| &Since::Gone)),
        before: Some(&before.model),
        cursor,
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
