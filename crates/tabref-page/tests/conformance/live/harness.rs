use std::sync::Once;

use serde_json::Value;
use tabref_cdp::{CdpConnection, activate_target};
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, Block, Engine, EngineConfig, Item, Locator, PageModel,
    SettleConfig, Since, TabId, Target,
};
use tabref_page::LegacyEngine;

use crate::common::{Chrome, connect_to, deadline, launch, live, open_tab, serve};

static MIRROR_UNAVAILABLE: Once = Once::new();
pub(super) const MIRROR_NOTICE: &str = "mirror engine not available";
pub(super) const SILENCE_CHILD: &str = "TABREF_CONFORMANCE_SILENCE_CHILD";

struct Session {
    connection: CdpConnection,
    tab: TabId,
    _chrome: Chrome,
}

pub(super) struct Page<'a> {
    pub engine: Box<dyn Engine + 'a>,
    pub tab: TabId,
    pub legacy: bool,
}

enum TabSetup {
    Background,
    Download,
    Foreground,
}

fn engine_under_test(
    session: &mut Option<Session>,
    setup: impl FnOnce() -> Session,
    config: EngineConfig,
) -> Option<Page<'_>> {
    match std::env::var("TABREF_ENGINE").as_deref() {
        Ok("mirror") => {
            MIRROR_UNAVAILABLE.call_once(|| eprintln!("{MIRROR_NOTICE}"));
            None
        }
        Ok("legacy") | Err(std::env::VarError::NotPresent) => {
            let Session {
                connection, tab, ..
            } = session.get_or_insert_with(setup);
            let mut engine = LegacyEngine::new(connection, config, None);
            engine.set_current_tab(tab.clone());
            Some(Page {
                engine: Box::new(engine),
                tab: tab.clone(),
                legacy: true,
            })
        }
        other => panic!("expected TABREF_ENGINE=legacy or mirror, got {other:?}"),
    }
}

pub(super) fn config() -> EngineConfig {
    EngineConfig {
        record_cap: 5,
        settle: SettleConfig {
            hard_cap_ms: 1_000,
            ..SettleConfig::default()
        },
        ..EngineConfig::default()
    }
}

pub(super) fn run(pages: &[(&str, &str)], config: EngineConfig, test: impl FnOnce(&mut Page<'_>)) {
    run_at(
        config,
        || format!("http://127.0.0.1:{}/", serve(pages)),
        false,
        test,
    );
}

pub(super) fn run_at(
    config: EngineConfig,
    url: impl FnOnce() -> String,
    downloads: bool,
    test: impl FnOnce(&mut Page<'_>),
) {
    run_session(
        config,
        url,
        if downloads {
            TabSetup::Download
        } else {
            TabSetup::Background
        },
        None::<fn(&mut Page<'_>)>,
        |page, _| test(page),
    );
}

pub(super) fn run_foreground(
    pages: &[(&str, &str)],
    config: EngineConfig,
    test: impl FnOnce(&mut Page<'_>),
) {
    run_session(
        config,
        || format!("http://127.0.0.1:{}/", serve(pages)),
        TabSetup::Foreground,
        None::<fn(&mut Page<'_>)>,
        |page, _| test(page),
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
    let setup = || {
        let url = url();
        let chrome = launch();
        let mut connection = connect_to(&chrome);
        if matches!(setup_tab, TabSetup::Download) {
            tabref_page::enable_downloads(
                &mut connection,
                Some(&chrome.browser.profile_dir),
                deadline(),
            )
            .unwrap();
        }
        let tab = open_tab(&mut connection, &url).target_id;
        if matches!(setup_tab, TabSetup::Foreground) {
            activate_target(&mut connection, &tab, deadline()).unwrap();
        }
        Session {
            connection,
            tab,
            _chrome: chrome,
        }
    };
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

impl Page<'_> {
    pub fn act(&mut self, target: Target, action: Action) -> ActionOutcome {
        self.engine
            .act(&self.tab, target, action, ActOptions::default(), deadline())
            .unwrap()
    }

    pub fn click(&mut self, name: &str) -> ActionOutcome {
        self.act(named(name), Action::Click { count: 1 })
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
