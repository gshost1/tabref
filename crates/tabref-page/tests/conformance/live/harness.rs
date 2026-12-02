use std::sync::Mutex;

use serde_json::Value;
use tabref_cdp::{
    BrowserEndpoint, CdpConnection, activate_target, attach_to_target, connect, list_frames,
};
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, Block, Engine, EngineConfig, Item, Locator, OpenOutcome,
    PageModel, SettleEnd, Since, TabId, Target,
};
use tabref_page::LegacyEngine;
use tabref_page::engine::MirrorEngine;

use crate::common::{Chrome, connect_to, deadline, launch, live, open_tab, serve};

pub(super) const MIRROR_NOTICE: &str = "MIRROR NOT TESTED: mirror engine not available";
pub(super) const SILENCE_CHILD: &str = "TABREF_CONFORMANCE_SILENCE_CHILD";
pub(super) static TIMING_ROWS: Mutex<()> = Mutex::new(());

struct Session {
    connection: CdpConnection,
    tab: TabId,
    endpoint: BrowserEndpoint,
    _chrome: Chrome,
}

pub(super) struct Page<'a> {
    pub engine: Box<dyn Engine + 'a>,
    pub tab: TabId,
    pub legacy: bool,
    endpoint: BrowserEndpoint,
}

pub(super) enum TabSetup {
    Background,
    Foreground,
    ForegroundDownload,
}

fn engine_under_test(
    session: &mut Option<Session>,
    setup: impl FnOnce() -> Session,
    config: EngineConfig,
) -> Option<Page<'_>> {
    match std::env::var("TABREF_ENGINE").as_deref() {
        Ok("mirror") => {
            let Session { tab, endpoint, .. } = session.get_or_insert_with(setup);
            let mut engine = MirrorEngine::new(connect(endpoint, deadline()).unwrap(), config);
            engine.set_current_tab(Some(tab.clone()));
            Some(Page {
                engine: Box::new(engine),
                tab: tab.clone(),
                legacy: false,
                endpoint: endpoint.clone(),
            })
        }
        Ok("legacy") | Err(std::env::VarError::NotPresent) => {
            let Session {
                connection,
                tab,
                endpoint,
                ..
            } = session.get_or_insert_with(setup);
            let mut engine = LegacyEngine::new(connection, config, None);
            engine.set_current_tab(tab.clone());
            Some(Page {
                engine: Box::new(engine),
                tab: tab.clone(),
                legacy: true,
                endpoint: endpoint.clone(),
            })
        }
        other => panic!("expected TABREF_ENGINE=legacy or mirror, got {other:?}"),
    }
}

pub(super) fn config() -> EngineConfig {
    EngineConfig::default()
}

#[test]
fn mirror_engine_is_wired() {
    if live() && std::env::var("TABREF_ENGINE").as_deref() == Ok("mirror") {
        let mut session = None;
        let engine = engine_under_test(
            &mut session,
            || {
                open_session(
                    format!("http://127.0.0.1:{}/", serve(&[("/", "<p>Mirror</p>")])),
                    TabSetup::Background,
                )
            },
            config(),
        );
        assert!(engine.is_some(), "{MIRROR_NOTICE}");
    }
}

pub(super) fn run(pages: &[(&str, &str)], config: EngineConfig, test: impl FnOnce(&mut Page<'_>)) {
    run_at(
        config,
        || format!("http://127.0.0.1:{}/", serve(pages)),
        TabSetup::Background,
        test,
    );
}

pub(super) fn run_at(
    config: EngineConfig,
    url: impl FnOnce() -> String,
    setup: TabSetup,
    test: impl FnOnce(&mut Page<'_>),
) {
    run_session(config, url, setup, None::<fn(&mut Page<'_>)>, |page, _| {
        test(page)
    });
}

pub(super) fn run_foreground(
    pages: &[(&str, &str)],
    config: EngineConfig,
    test: impl FnOnce(&mut Page<'_>),
) {
    run_at(
        config,
        || format!("http://127.0.0.1:{}/", serve(pages)),
        TabSetup::Foreground,
        test,
    );
}

pub(super) fn run_with_issuer<T>(
    config: EngineConfig,
    url: impl FnOnce() -> String,
    issue: impl FnOnce(&mut Page<'_>) -> T,
    test: impl FnOnce(&mut Page<'_>, T),
) {
    run_session(
        config,
        url,
        TabSetup::Background,
        Some(issue),
        |page, issued| test(page, issued.unwrap()),
    );
}

/// §2 and §10.4: Legacy's token-hash IDs are stable across engine instances.
fn run_session<T>(
    config: EngineConfig,
    url: impl FnOnce() -> String,
    setup_tab: TabSetup,
    issue: Option<impl FnOnce(&mut Page<'_>) -> T>,
    test: impl FnOnce(&mut Page<'_>, Option<T>),
) {
    if !live() {
        return;
    }
    if std::env::var_os(SILENCE_CHILD).is_some() {
        std::panic::set_hook(Box::new(|_| {}));
    }
    let mut session = None;
    let setup = || open_session(url(), setup_tab);
    let Some(mut issuer) = engine_under_test(&mut session, setup, config.clone()) else {
        return;
    };
    let Some(issue) = issue else {
        test(&mut issuer, None);
        return;
    };
    let issued = issue(&mut issuer);
    if issuer.legacy {
        test(&mut issuer, Some(issued));
        return;
    }
    drop(issuer);
    let mut page = engine_under_test(&mut session, || unreachable!(), config).unwrap();
    test(&mut page, Some(issued));
}

fn open_session(url: String, setup: TabSetup) -> Session {
    let chrome = launch();
    let endpoint = chrome.browser.endpoint().unwrap();
    let mut connection = connect_to(&chrome);
    if matches!(setup, TabSetup::ForegroundDownload) {
        tabref_page::enable_downloads(
            &mut connection,
            Some(&chrome.browser.profile_dir),
            deadline(),
        )
        .unwrap();
    }
    let tab = open_tab(&mut connection, &url).target_id;
    if matches!(setup, TabSetup::Foreground | TabSetup::ForegroundDownload) {
        activate_target(&mut connection, &tab, deadline()).unwrap();
    }
    Session {
        connection,
        tab,
        endpoint,
        _chrome: chrome,
    }
}
impl Page<'_> {
    pub fn frame_id(&self, url: &str) -> String {
        let limit = deadline();
        let mut connection = connect(&self.endpoint, limit).unwrap();
        let page = attach_to_target(&mut connection, &self.tab, limit).unwrap();
        list_frames(&mut connection, &page, limit)
            .unwrap()
            .into_iter()
            .find(|frame| frame.url == url)
            .unwrap_or_else(|| panic!("missing frame for {url}"))
            .frame_id
    }

    pub fn act(&mut self, target: Target, action: Action) -> ActionOutcome {
        self.engine
            .act(&self.tab, target, action, ActOptions::default(), deadline())
            .unwrap()
    }

    pub fn click(&mut self, name: &str) -> ActionOutcome {
        self.act(named(name), Action::Click { count: 1 })
    }

    /// §7 and §10.4: Legacy never reports Busy, including on open.
    pub fn open(&mut self, url: &str) -> OpenOutcome {
        let outcome = self.engine.open(url, false, deadline()).unwrap();
        if self.legacy {
            assert_ne!(outcome.settle.end, SettleEnd::Busy, "{:?}", outcome.settle);
        }
        outcome
    }

    pub fn look(&mut self) -> PageModel {
        self.engine
            .look(&self.tab, None, None, deadline())
            .unwrap()
            .model
    }

    pub fn eval(&mut self, script: &str) -> Value {
        self.engine.eval(&self.tab, script, deadline()).unwrap()
    }

    pub fn since(&mut self, version: u64) -> Since {
        self.engine.changes_since(&self.tab, version).unwrap()
    }

    pub fn legacy_gone(&mut self, version: u64) {
        assert_eq!(
            self.since(version),
            Since::Gone,
            "legacy changes_since({version})"
        );
    }
}

pub(super) fn named(name: &str) -> Target {
    Target::Locate(Locator {
        name: Some(name.into()),
        ..Locator::default()
    })
}

pub(super) fn items(block: &Block) -> Vec<&Item> {
    let mut result = Vec::new();
    for item in &block.items {
        result.push(item);
        if let Item::Block(block) = item {
            result.extend(items(block));
        }
    }
    result
}
