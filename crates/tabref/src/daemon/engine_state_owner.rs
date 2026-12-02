use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use tabref_cdp::{
    BrowserEndpoint, EndpointSource, ListenerVerdict, check_listener, connect, connect_held,
    is_chrome_family,
};
use tabref_core::{
    AppError, Deadline,
    contract::{Engine, EngineConfig, Look, NodeId, TabId, WaitFor, WaitOutcome},
};
use tabref_page::engine::{MirrorEngine, MirrorWaitState};

use crate::session::Session;

use super::{EngineKind, WaitEngine, requested};

const WAIT_SLICE: Duration = Duration::from_millis(100);
const WAIT_RELEASE: Duration = Duration::from_millis(1);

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
        let mut slot = self
            .owner
            .lock()
            .map_err(|_| AppError::internal("Mirror browser owner is unusable"))?;
        let engine = engine(&mut slot, self.config.clone(), self.session)?;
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
        let mut state = MirrorWaitState::default();
        sliced_wait(deadline, |slice| {
            self.with_mirror(|engine| engine.wait_slice(tab, condition, slice, &mut state))?
        })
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

fn sliced_wait<T>(
    deadline: Deadline,
    mut wait: impl FnMut(Deadline) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let mut last_timeout = None;
    loop {
        if deadline.is_expired()
            && let Some(error) = last_timeout.take()
        {
            return Err(error);
        }
        let slice = deadline.capped(WAIT_SLICE);
        match wait(slice) {
            Err(error) if error.kind() == Some("wait_timeout") => {
                if deadline.is_expired() {
                    return Err(error);
                }
                last_timeout = Some(error);
                std::thread::sleep(WAIT_RELEASE);
            }
            result => return result,
        }
    }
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use super::*;

    fn wait_timeout() -> AppError {
        AppError::timeout("not yet").with_details(serde_json::json!({"kind": "wait_timeout"}))
    }

    #[test]
    fn wait_slices_cap_each_engine_deadline() {
        let deadline = Deadline::after(180).expect("test deadline");
        let mut slices = Vec::new();
        let result: Result<(), AppError> = sliced_wait(deadline, |slice| {
            slices.push(slice.remaining());
            thread::sleep(slice.remaining().min(Duration::from_millis(5)));
            Err(wait_timeout())
        });
        assert_eq!(result.unwrap_err().kind(), Some("wait_timeout"));
        assert!(slices.len() >= 2, "{slices:?}");
        assert!(
            slices.iter().all(|remaining| *remaining <= WAIT_SLICE),
            "{slices:?}"
        );
        assert!(deadline.is_expired());
    }

    #[test]
    fn wait_slices_release_their_exclusion_between_polls() {
        let owner = Arc::new(Mutex::new(()));
        let acquired = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let competitor = {
            let owner = Arc::clone(&owner);
            let acquired = Arc::clone(&acquired);
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if owner.try_lock().is_ok() {
                        acquired.store(true, Ordering::SeqCst);
                        break;
                    }
                    thread::yield_now();
                }
            })
        };
        let deadline = Deadline::after(60).expect("test deadline");
        let result: Result<(), AppError> = sliced_wait(deadline, |_| {
            let _guard = owner
                .lock()
                .map_err(|_| AppError::internal("poisoned test lock"))?;
            Err(wait_timeout())
        });
        stop.store(true, Ordering::SeqCst);
        competitor.join().expect("competitor thread");
        assert_eq!(result.unwrap_err().kind(), Some("wait_timeout"));
        assert!(acquired.load(Ordering::SeqCst));
    }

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
