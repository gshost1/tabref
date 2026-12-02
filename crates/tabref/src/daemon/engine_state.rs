use std::path::PathBuf;

use tabref_core::{
    AppError, Deadline,
    contract::{Look, NodeId, TabId, WaitFor, WaitOutcome},
};

#[cfg(unix)]
#[path = "engine_state_owner.rs"]
mod owner;

#[cfg(unix)]
#[path = "engine_state_slicing.rs"]
mod slicing;

#[cfg(unix)]
#[allow(unused_imports)]
pub(crate) use owner::with_engine;

#[cfg(unix)]
pub(crate) use owner::with_wait_engine;

#[cfg(unix)]
pub(crate) use owner::EngineState;

pub(crate) trait WaitEngine {
    fn look(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError>;

    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError>;
}

struct DirectWaitEngine<'a> {
    engine: &'a mut dyn tabref_core::contract::Engine,
}

impl WaitEngine for DirectWaitEngine<'_> {
    fn look(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError> {
        self.engine.look(tab, root, since, deadline)
    }

    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        self.engine.wait(tab, condition, deadline)
    }
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub(crate) fn with_engine<T>(
    session: &mut crate::session::Session,
    download_folder: Option<PathBuf>,
    operation: impl FnOnce(&mut dyn tabref_core::contract::Engine) -> Result<T, AppError>,
) -> Result<T, AppError> {
    legacy(session, download_folder, operation)
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub(crate) fn with_wait_engine<T>(
    session: &mut crate::session::Session,
    download_folder: Option<PathBuf>,
    operation: impl FnOnce(&mut dyn WaitEngine) -> Result<T, AppError>,
) -> Result<T, AppError> {
    legacy_wait(session, download_folder, operation)
}

#[allow(dead_code)]
fn legacy<R>(
    session: &mut crate::session::Session,
    download_folder: Option<PathBuf>,
    operation: impl FnOnce(&mut dyn tabref_core::contract::Engine) -> R,
) -> R {
    let tab = session.known_tab().map(str::to_owned);
    let launched = session.launched_by_tabref();
    let mut legacy = tabref_page::engine::LegacyEngine::new(
        session.connection(),
        tabref_core::contract::EngineConfig::default(),
        download_folder,
    );
    if let Some(tab) = tab {
        legacy.set_current_tab(tab);
    }
    legacy.set_launched_by_tabref(launched);
    operation(&mut legacy)
}

fn legacy_wait<R>(
    session: &mut crate::session::Session,
    download_folder: Option<PathBuf>,
    operation: impl FnOnce(&mut dyn WaitEngine) -> R,
) -> R {
    legacy(session, download_folder, |engine| {
        let mut direct = DirectWaitEngine { engine };
        operation(&mut direct)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EngineKind {
    Legacy,
    Mirror,
}

pub(crate) fn requested() -> EngineKind {
    parse(std::env::var("TABREF_ENGINE").ok().as_deref())
}

fn parse(value: Option<&str>) -> EngineKind {
    match value {
        Some("mirror") => EngineKind::Mirror,
        _ => EngineKind::Legacy,
    }
}

pub(crate) fn running() -> EngineKind {
    #[cfg(unix)]
    if EngineState::installed() {
        return EngineKind::Mirror;
    }
    EngineKind::Legacy
}

pub(crate) fn name(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Legacy => "legacy",
        EngineKind::Mirror => "mirror",
    }
}

#[cfg(test)]
mod tests {
    use super::{EngineKind, name, parse, running};

    #[test]
    fn only_mirror_selects_the_mirror_request() {
        assert_eq!(parse(Some("mirror")), EngineKind::Mirror);
        for value in [
            None,
            Some("legacy"),
            Some(""),
            Some("Mirror"),
            Some("other"),
        ] {
            assert_eq!(parse(value), EngineKind::Legacy);
        }
    }

    #[test]
    fn without_an_installed_mirror_running_reports_legacy() {
        #[cfg(unix)]
        let _serial = super::owner::tests::STATE_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(running(), EngineKind::Legacy);
    }

    #[test]
    fn status_uses_the_wire_names() {
        assert_eq!(name(EngineKind::Legacy), "legacy");
        assert_eq!(name(EngineKind::Mirror), "mirror");
    }
}
