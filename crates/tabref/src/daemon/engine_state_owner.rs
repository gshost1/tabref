use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use tabref_cdp::{
    BrowserEndpoint, EndpointSource, ListenerVerdict, check_listener, connect, connect_held,
    is_chrome_family,
};
use tabref_core::{
    AppError, Deadline,
    contract::{Engine, EngineConfig},
};
use tabref_page::engine::MirrorEngine;

use crate::session::Session;

use super::{EngineKind, requested};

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
