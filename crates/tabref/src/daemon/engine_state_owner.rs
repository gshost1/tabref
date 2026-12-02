use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use tabref_cdp::{
    BrowserEndpoint, EndpointSource, ListenerVerdict, check_listener, connect, connect_held,
    is_chrome_family,
};
use tabref_core::{
    AppError, Deadline,
    contract::{Engine, EngineConfig, Look, NodeId, TabId, WaitFor, WaitOutcome},
};
use tabref_page::engine::MirrorEngine;

use crate::session::Session;

use super::{
    EngineKind, WaitEngine, requested,
    slicing::{WAIT_SLICE, WaitVerification, lock_until, sliced_wait_with_timeout},
};

static STATE: Mutex<Option<EngineState>> = Mutex::new(None);

pub(crate) struct EngineState {
    config: EngineConfig,
    browsers: Vec<(BrowserEndpoint, BrowserOwner)>,
}

type BrowserOwner = Arc<Mutex<Option<MirrorEngine>>>;

impl EngineState {
    pub(crate) fn start(config: EngineConfig) {
        if requested() == EngineKind::Mirror
            && std::env::var_os(super::super::NO_DAEMON_ENV).is_none_or(|value| value.is_empty())
            && let Ok(mut state) = STATE.lock()
        {
            *state = Some(Self {
                config,
                browsers: Vec::new(),
            });
        }
    }

    pub(super) fn installed() -> bool {
        STATE.lock().is_ok_and(|state| {
            state.as_ref().is_some_and(|state| {
                state.browsers.iter().any(|(_, owner)| {
                    owner.try_lock().map_or(true, |engine| {
                        engine.as_ref().is_some_and(MirrorEngine::is_alive)
                    })
                })
            })
        })
    }

    pub(crate) fn tick() {
        let owners = STATE
            .try_lock()
            .ok()
            .and_then(|state| {
                Some(
                    state
                        .as_ref()?
                        .browsers
                        .iter()
                        .map(|(_, owner)| owner.clone())
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        for owner in owners {
            if let Ok(mut engine) = owner.try_lock()
                && let Some(engine) = engine.as_mut()
                && let Ok(deadline) = Deadline::after(50)
            {
                engine.tick(deadline);
            }
        }
    }

    pub(crate) fn shutdown() {
        if let Some(state) = STATE.lock().ok().and_then(|mut lock| lock.take())
            && let Ok(deadline) = Deadline::after(250)
        {
            for (_, owner) in state.browsers {
                if let Ok(mut engine) = owner.lock()
                    && let Some(engine) = engine.take()
                {
                    engine.shutdown(deadline);
                }
            }
        }
    }

    fn owner(endpoint: &BrowserEndpoint) -> Option<(BrowserOwner, EngineConfig)> {
        let mut lock = STATE.lock().ok()?;
        let state = lock.as_mut()?;
        Some((state.browser_slot(endpoint), state.config.clone()))
    }

    fn browser_slot(&mut self, endpoint: &BrowserEndpoint) -> BrowserOwner {
        if let Some((_, owner)) = self.browsers.iter().find(|(known, _)| {
            known.websocket_url == endpoint.websocket_url && known.source == endpoint.source
        }) {
            owner.clone()
        } else {
            let owner = Arc::new(Mutex::new(None));
            self.browsers.push((endpoint.clone(), owner.clone()));
            owner
        }
    }
}

struct MirrorWaitEngine<'a> {
    owner: BrowserOwner,
    config: EngineConfig,
    session: &'a mut Session,
    download_folder: Option<PathBuf>,
}

impl MirrorWaitEngine<'_> {
    fn ready(&mut self) -> Result<(), AppError> {
        self.with_mirror(|_| ())
    }

    fn with_mirror<R>(
        &mut self,
        operation: impl FnOnce(&mut MirrorEngine) -> R,
    ) -> Result<R, AppError> {
        let owner = Arc::clone(&self.owner);
        let mut slot = owner
            .lock()
            .map_err(|_| AppError::internal("Mirror browser owner is unusable"))?;
        self.with_locked_mirror(&mut slot, operation)
    }

    fn with_mirror_deadline<R>(
        &mut self,
        deadline: Deadline,
        operation: impl FnOnce(&mut MirrorEngine) -> R,
    ) -> Result<Option<R>, AppError> {
        let owner = Arc::clone(&self.owner);
        let Some(mut slot) = lock_until(&owner, deadline)? else {
            return Ok(None);
        };
        self.with_locked_mirror(&mut slot, operation).map(Some)
    }

    fn with_locked_mirror<R>(
        &mut self,
        slot: &mut Option<MirrorEngine>,
        operation: impl FnOnce(&mut MirrorEngine) -> R,
    ) -> Result<R, AppError> {
        let engine = engine(slot, self.config.clone(), self.session)?;
        engine.set_download_folder(self.download_folder.clone());
        let result = operation(engine);
        engine.connection().set_cancel(None);
        Ok(result)
    }

    fn sliced_wait(
        &mut self,
        tab: &TabId,
        condition: &WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        let state = RefCell::new(MirrorEngine::wait_state());
        let mut verification = WaitVerification::new();
        let result = sliced_wait_with_timeout(
            deadline,
            |outer| {
                let acquired = self.with_mirror_deadline(outer, |engine| {
                    verification.capture(|| engine.before_verify(tab));
                    let slice = outer.capped(WAIT_SLICE);
                    let result = engine.wait_slice(
                        tab,
                        condition,
                        (slice, outer),
                        state.borrow_mut().as_mut(),
                    );
                    verification.finish(&result, outer, |before| {
                        engine.verify_settle(tab, before, outer)
                    });
                    result
                })?;
                acquired.map_or_else(
                    || {
                        Err(MirrorEngine::wait_timeout(
                            condition,
                            state.borrow().as_ref(),
                            outer,
                        ))
                    },
                    |result| result,
                )
            },
            || MirrorEngine::wait_timeout(condition, state.borrow().as_ref(), deadline),
        );
        verification.outcome(result)
    }
}

impl WaitEngine for MirrorWaitEngine<'_> {
    fn look(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError> {
        self.with_mirror(|engine| engine.look(tab, root, since, deadline))?
    }

    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        if sliceable(&condition) {
            self.sliced_wait(tab, &condition, deadline)
        } else {
            self.with_mirror(|engine| engine.wait(tab, condition, deadline))?
        }
    }
}

fn sliceable(condition: &WaitFor) -> bool {
    !matches!(condition, WaitFor::Idle | WaitFor::Download)
}

fn engine<'a>(
    owner: &'a mut Option<MirrorEngine>,
    config: EngineConfig,
    session: &mut Session,
) -> Result<&'a mut MirrorEngine, AppError> {
    let deadline = session.deadline();
    let tab = session.tab_id()?;
    if owner.as_ref().is_none_or(|engine| !engine.is_alive()) {
        let endpoint = session.endpoint();
        let connection = match check_listener(endpoint.port(), &is_chrome_family) {
            ListenerVerdict::Trusted(held) => connect_held(endpoint, &held, deadline)?,
            _ if endpoint.source != EndpointSource::DevToolsActivePort => {
                connect(endpoint, deadline)?
            }
            _ => {
                return Err(AppError::internal(
                    "Cannot open a verified mirror connection",
                ));
            }
        };
        *owner = Some(MirrorEngine::new(connection, config));
    }
    let engine = owner
        .as_mut()
        .ok_or_else(|| AppError::internal("Missing mirror owner"))?;
    engine.connection().inherit_guard(session.connection());
    engine.connection().inherit_cancel(session.connection());
    if let Err(error) = engine.hold(&tab, deadline) {
        engine.connection().set_cancel(None);
        return Err(error);
    }
    engine.set_current_tab(Some(tab));
    Ok(engine)
}

#[allow(dead_code)]
pub(crate) fn with_engine<R>(
    session: &mut Session,
    download_folder: Option<PathBuf>,
    operation: impl FnOnce(&mut dyn Engine) -> R,
) -> R {
    if let Some((owner, config)) = EngineState::owner(session.endpoint())
        && let Ok(mut slot) = owner.lock()
        && let Ok(engine) = engine(&mut slot, config, session)
    {
        engine.set_download_folder(download_folder);
        let result = operation(engine);
        engine.connection().set_cancel(None);
        return result;
    }
    super::legacy(session, download_folder, operation)
}

pub(crate) fn with_wait_engine<R>(
    session: &mut Session,
    download_folder: Option<PathBuf>,
    operation: impl FnOnce(&mut dyn WaitEngine) -> R,
) -> R {
    if let Some((owner, config)) = EngineState::owner(session.endpoint()) {
        let mut mirror = MirrorWaitEngine {
            owner,
            config,
            session: &mut *session,
            download_folder: download_folder.clone(),
        };
        if mirror.ready().is_ok() {
            return operation(&mut mirror);
        }
    }
    super::legacy_wait(session, download_folder, operation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_in_flight_browser_does_not_lock_another_browser() -> Result<(), AppError> {
        let mut state = EngineState {
            config: EngineConfig::default(),
            browsers: Vec::new(),
        };
        let endpoint = |port| -> Result<BrowserEndpoint, AppError> {
            Ok(BrowserEndpoint {
                websocket_url: tabref_cdp::WebSocketUrl::parse(&format!(
                    "ws://127.0.0.1:{port}/devtools/browser/test"
                ))?,
                source: EndpointSource::WebSocketUrl,
                product: None,
                user_agent: None,
            })
        };
        let first_endpoint = endpoint(9222)?;
        let first = state.browser_slot(&first_endpoint);
        let _in_flight = first
            .lock()
            .map_err(|_| AppError::internal("Poisoned browser owner"))?;
        let same = state.browser_slot(&first_endpoint);
        let other = state.browser_slot(&endpoint(9223)?);
        assert!(same.try_lock().is_err());
        assert!(other.try_lock().is_ok());
        Ok(())
    }
}
