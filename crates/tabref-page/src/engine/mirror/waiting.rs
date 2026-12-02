use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::{
    AppError, Deadline,
    contract::{
        Block, ElementState, Item, Locator, NodeId, PageModel, ScopeKind, StateWait, TabId, Target,
        WaitFor, WaitOutcome, role_words::role_word,
    },
};

use crate::locate::name_match::normalize;
use crate::secret_value::HIDDEN_VALUE;

use super::{
    super::shared::{refusals::target_kind, waiting::timed_out},
    MirrorEngine,
};

pub(crate) struct MirrorWaitState {
    now: String,
    element: Option<NodeId>,
    secret: bool,
    seen_secret: bool,
}

impl Default for MirrorWaitState {
    fn default() -> Self {
        Self {
            now: "gone".to_owned(),
            element: None,
            secret: true,
            seen_secret: false,
        }
    }
}

impl MirrorEngine {
    pub fn wait_state() -> Box<dyn std::any::Any> {
        Box::new(MirrorWaitState::default())
    }

    pub fn wait_slice(
        &mut self,
        tab: &TabId,
        condition: &WaitFor,
        (slice, outer): (Deadline, Deadline),
        wait_state: &mut dyn std::any::Any,
    ) -> Result<WaitOutcome, AppError> {
        let Some(wait_state) = wait_state.downcast_mut::<MirrorWaitState>() else {
            return Err(AppError::internal("Mirror wait state type mismatch"));
        };
        if slice.is_expired() {
            return Err(if outer.is_expired() {
                slice.timeout_error()
            } else {
                wait_timeout_error(condition, wait_state, slice)
            });
        }
        let before = self.before_verify(tab);
        let result = self.wait_model_with(tab, condition, (slice, outer), wait_state);
        let verified = self.verify_settle(tab, before.as_ref(), slice);
        result.and_then(|outcome| verified.map(|()| outcome))
    }

    fn wait_model_with(
        &mut self,
        tab: &TabId,
        condition: &WaitFor,
        (slice, outer): (Deadline, Deadline),
        wait_state: &mut MirrorWaitState,
    ) -> Result<WaitOutcome, AppError> {
        self.hold(tab, slice)?;
        if matches!(condition, WaitFor::Idle) {
            self.sync(tab, slice)?;
            self.tabs
                .get_mut(tab)
                .ok_or_else(|| AppError::stale_ref(tab))?
                .event_log
                .watch_idle(Some(Instant::now()));
            let result = self.poll_wait(tab, condition, (slice, outer), wait_state);
            if let Some(state) = self.tabs.get_mut(tab) {
                state.event_log.watch_idle(None);
            }
            return result;
        }
        self.poll_wait(tab, condition, (slice, outer), wait_state)
    }

    fn poll_wait(
        &mut self,
        tab: &TabId,
        condition: &WaitFor,
        (slice, outer): (Deadline, Deadline),
        wait_state: &mut MirrorWaitState,
    ) -> Result<WaitOutcome, AppError> {
        let deadline = slice;
        if matches!(condition, WaitFor::Download) {
            crate::enable_downloads(
                self.connection.connection(),
                self.download_folder.as_deref(),
                deadline,
            )?;
        }
        loop {
            if deadline.is_expired() {
                break;
            }
            match self.sync(tab, deadline) {
                Err(error) if tabref_cdp::is_timeout(&error) && deadline.is_expired() => break,
                result => result?,
            }
            let tab_state = self
                .tabs
                .get_mut(tab)
                .ok_or_else(|| AppError::stale_ref(tab))?;
            let model = tab_state
                .history
                .current()
                .ok_or_else(|| AppError::internal("Mirror has no readable document"))?;
            let outcome = match condition {
                WaitFor::Text(text) => {
                    shows(model, text).then_some(WaitOutcome::Text { held: true })
                }
                WaitFor::Gone(text) => {
                    (!shows(model, text)).then_some(WaitOutcome::Gone { held: true })
                }
                WaitFor::Url(part) => model
                    .url
                    .contains(part)
                    .then(|| WaitOutcome::Url(Some(model.url.clone()))),
                WaitFor::Idle => tab_state
                    .event_log
                    .idle(
                        Duration::from_millis(500),
                        Duration::from_millis(u64::from(self.config.settle.network_cap_ms)),
                    )
                    .then_some(WaitOutcome::Idle { held: true }),
                WaitFor::Download => tab_state
                    .event_log
                    .next_download()
                    .map(|event| WaitOutcome::Download(Some(event))),
                WaitFor::Element { target, state } => {
                    let id = match target {
                        Target::Id(id) => {
                            if let Err(code) = self.ids.check_id(tab, *id)
                                && !state.absent()
                            {
                                return Err(AppError::stale_ref("{ref}")
                                    .with_details(json!({"kind": code, "node_id": id})));
                            }
                            Some(*id)
                        }
                        Target::Locate(locator) => {
                            if wait_state.element.is_none() {
                                wait_state.element = find_locator(model, locator)?;
                            }
                            wait_state.element
                        }
                        _ => return Err(target_kind()),
                    };
                    let (mut held, mut label) = element_state(model, id, state);
                    if let ElementState::Value(expected) = state {
                        let is_secret = id.is_some_and(|id| {
                            secret_control(model, id) || state_frame_secret(tab_state, id)
                        });
                        if let Some(id) = id
                            && label != "gone"
                        {
                            let probed = self.token(tab, id, deadline).and_then(|(page, token)| {
                                super::password::value_probe(
                                    self.connection.connection(),
                                    &page,
                                    &token,
                                    expected,
                                    deadline,
                                )
                            });
                            let (live_secret, matches) = match probed {
                                Ok(probed) => probed,
                                Err(error) if slice_timeout(&error, slice, outer) => break,
                                Err(error) => return Err(error),
                            };
                            wait_state.seen_secret |= is_secret || live_secret;
                            wait_state.secret = wait_state.seen_secret;
                            if wait_state.secret {
                                label = format!("value {HIDDEN_VALUE:?}");
                                held = matches;
                            }
                        } else if label != "gone" {
                            wait_state.secret = false;
                        }
                    }
                    wait_state.now = label;
                    held.then(|| {
                        WaitOutcome::Element(StateWait {
                            held,
                            now: wait_state.now.clone(),
                        })
                    })
                }
            };
            if let Some(outcome) = outcome {
                return Ok(outcome);
            }
            std::thread::sleep(deadline.remaining().min(Duration::from_millis(20)));
        }
        Err(wait_timeout_error(condition, wait_state, deadline))
    }
}

fn slice_timeout(error: &AppError, slice: Deadline, outer: Deadline) -> bool {
    tabref_cdp::is_timeout(error) && slice.is_expired() && !outer.is_expired()
}

fn wait_timeout_error(
    condition: &WaitFor,
    wait_state: &MirrorWaitState,
    deadline: Deadline,
) -> AppError {
    match condition {
        WaitFor::Text(text) => timed_out(&format!("text {text:?} to appear"), deadline),
        WaitFor::Gone(text) => timed_out(&format!("text {text:?} to go"), deadline),
        WaitFor::Url(part) => timed_out(&format!("the address to contain {part:?}"), deadline),
        WaitFor::Idle => timed_out("the network to go quiet", deadline),
        WaitFor::Element { target, state } => {
            let state = if wait_state.secret && matches!(state, ElementState::Value(_)) {
                format!("value {HIDDEN_VALUE:?}")
            } else {
                state.describe()
            };
            let target = match target {
                Target::Id(_) => "{ref}".to_owned(),
                Target::Locate(locator) => locator.describe(),
                _ => return target_kind(),
            };
            timed_out(&format!("{target} to be {state}"), deadline).with_details(
                json!({"kind": "wait_timeout", "state": state, "now": wait_state.now}),
            )
        }
        WaitFor::Download => AppError::timeout(format!(
            "no download started or finished within {} ms",
            deadline.elapsed().as_millis()
        ))
        .with_details(json!({"kind": "download_timeout", "timeout_ms": deadline.timeout_ms()})),
    }
}

fn flattened<'a>(block: &'a Block, result: &mut Vec<&'a Item>) {
    for item in &block.items {
        result.push(item);
        if let Item::Block(block) = item {
            flattened(block, result);
        }
    }
}

fn text_of(item: &Item) -> &str {
    match item {
        Item::Text { text, .. } => text,
        Item::Control(control) => &control.name,
        Item::Block(block) => block.label.as_deref().unwrap_or_default(),
        Item::Break { .. } => "",
    }
}

fn secret_control(model: &PageModel, id: NodeId) -> bool {
    let mut all = Vec::new();
    flattened(&model.body, &mut all);
    flattened(&model.dialogs, &mut all);
    all.into_iter().any(|item| {
        matches!(item, Item::Control(control)
        if control.id == id && (crate::mirror::password::password_role(&control.role)
            || control.states.iter().any(|state| state == "type=password")))
    })
}

fn state_frame_secret(tab: &super::live::Tab, id: NodeId) -> bool {
    tab.frames.values().any(|frame| {
        frame
            .projection
            .origin(id)
            .and_then(|dom| frame.dom.nodes.get(&dom))
            .is_some_and(|node| {
                node.is_secret()
                    || node
                        .attrs
                        .get("role")
                        .is_some_and(|role| crate::mirror::password::password_role(role))
            })
    })
}

fn shows(model: &PageModel, text: &str) -> bool {
    let mut all = Vec::new();
    flattened(&model.body, &mut all);
    flattened(&model.dialogs, &mut all);
    normalize(&all.into_iter().map(text_of).collect::<Vec<_>>().join(" "))
        .contains(&normalize(text))
}

fn find_locator(model: &PageModel, locator: &Locator) -> Result<Option<NodeId>, AppError> {
    let mut all = Vec::new();
    flattened(&model.body, &mut all);
    flattened(&model.dialogs, &mut all);
    if let Some(scope) = &locator.scope {
        let scope = normalize(scope);
        let Some(index) = all
            .iter()
            .position(|item| normalize(text_of(item)).contains(&scope))
        else {
            return Ok(None);
        };
        all = match (&locator.scope_kind, all[index]) {
            (ScopeKind::Within, Item::Block(block)) => {
                let mut scoped = Vec::new();
                flattened(block, &mut scoped);
                scoped
            }
            (ScopeKind::Within, _) => Vec::new(),
            (ScopeKind::After, _) => all.split_off(index + 1),
            (ScopeKind::Before, _) => {
                all.truncate(index);
                all.reverse();
                all
            }
        };
    }
    let name = locator.name.as_deref().map(normalize);
    let mut matches: Vec<_> = all
        .into_iter()
        .filter_map(|item| {
            let Item::Control(control) = item else {
                return None;
            };
            if locator.role.as_deref().is_some_and(|role| {
                !role_word(role).map_or(role == control.role, |roles| {
                    roles.contains(&control.role.as_str())
                })
            }) {
                return None;
            }
            let label = normalize(&control.name);
            let rank = match name.as_deref() {
                None => 0,
                Some(name) if label == name => 0,
                Some(name) if label.contains(name) => 1,
                _ => return None,
            };
            Some((rank, control.id))
        })
        .collect();
    matches.sort_by_key(|&(rank, _)| rank);
    if let Some(nth) = locator.nth {
        return Ok(nth
            .checked_sub(1)
            .and_then(|index| matches.get(index))
            .map(|&(_, id)| id));
    }
    match matches.as_slice() {
        [(rank, _), (next, _), ..]
            if rank == next
                && (locator.scope.is_none() || locator.scope_kind == ScopeKind::Within) =>
        {
            Err(AppError::invalid_args(format!(
                "multiple elements match {}",
                locator.describe()
            )))
        }
        [(_, id), ..] => Ok(Some(*id)),
        [] => Ok(None),
    }
}

fn element_state(model: &PageModel, id: Option<NodeId>, state: &ElementState) -> (bool, String) {
    let mut all = Vec::new();
    flattened(&model.body, &mut all);
    flattened(&model.dialogs, &mut all);
    let Some(item) = all.into_iter().find(|item| Some(item.id()) == id) else {
        return (state.absent(), "gone".into());
    };
    let (disabled, value) = match item {
        Item::Control(control) => (
            control.states.iter().any(|state| state == "disabled"),
            control.value.as_deref().unwrap_or(&control.name),
        ),
        _ => (false, text_of(item)),
    };
    match state {
        ElementState::Enabled => (
            !disabled,
            if disabled { "disabled" } else { "enabled" }.into(),
        ),
        ElementState::Value(expected) => (value == expected, format!("value {value:?}")),
        _ => (matches!(state, ElementState::Visible), "visible".into()),
    }
}
