use std::sync::Mutex;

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
    browsers: Vec<(BrowserEndpoint, MirrorEngine)>,
}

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
        STATE
            .lock()
            .ok()
            .and_then(|state| {
                Some(
                    state
                        .as_ref()?
                        .browsers
                        .iter()
                        .any(|(_, engine)| engine.is_alive()),
                )
            })
            .unwrap_or(false)
    }

    pub(crate) fn tick() {
        if let Ok(mut lock) = STATE.try_lock()
            && let Some(state) = lock.as_mut()
        {
            state.browsers.retain_mut(|(_, engine)| {
                if let Ok(deadline) = Deadline::after(50) {
                    engine.tick(deadline);
                }
                engine.is_alive()
            });
        }
    }

    pub(crate) fn shutdown() {
        if let Some(state) = STATE.lock().ok().and_then(|mut lock| lock.take())
            && let Ok(deadline) = Deadline::after(250)
        {
            for (_, engine) in state.browsers {
                engine.shutdown(deadline);
            }
        }
    }

    fn engine(&mut self, session: &mut Session) -> Result<&mut MirrorEngine, AppError> {
        let endpoint = session.endpoint().clone();
        let deadline = session.deadline();
        let tab = session.tab_id()?;
        let existing = self.browsers.iter().position(|(known, engine)| {
            known.websocket_url == endpoint.websocket_url
                && known.source == endpoint.source
                && engine.is_alive()
        });
        let engine = if let Some(index) = existing {
            &mut self.browsers[index].1
        } else {
            let mut connection = match check_listener(endpoint.port(), &is_chrome_family) {
                ListenerVerdict::Trusted(held) => connect_held(&endpoint, &held, deadline)?,
                _ if endpoint.source != EndpointSource::DevToolsActivePort => {
                    connect(&endpoint, deadline)?
                }
                _ => {
                    return Err(AppError::internal(
                        "Cannot open a verified mirror connection",
                    ));
                }
            };
            connection.inherit_guard(session.connection());
            connection.inherit_cancel(session.connection());
            let mut engine = MirrorEngine::new(connection, self.config.clone());
            engine.hold(&tab, deadline)?;
            self.browsers.push((endpoint, engine));
            &mut self
                .browsers
                .last_mut()
                .ok_or_else(|| AppError::internal("Missing mirror owner"))?
                .1
        };
        engine.connection().inherit_guard(session.connection());
        engine.connection().inherit_cancel(session.connection());
        if let Err(error) = engine.hold(&tab, deadline) {
            engine.connection().set_cancel(None);
            return Err(error);
        }
        engine.set_current_tab(Some(tab));
        Ok(engine)
    }
}

#[allow(dead_code)]
pub(crate) fn with_engine<R>(
    session: &mut Session,
    operation: impl FnOnce(&mut dyn Engine) -> R,
) -> R {
    if let Ok(mut lock) = STATE.lock()
        && let Some(state) = lock.as_mut()
        && let Ok(engine) = state.engine(session)
    {
        let result = operation(engine);
        engine.connection().set_cancel(None);
        return result;
    }
    super::legacy(session, operation)
}
