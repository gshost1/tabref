use std::sync::Once;

use serde_json::Value;
use tabref_cdp::CdpConnection;
use tabref_core::contract::{Engine, EngineConfig, PageModel, SettleConfig, Since, TabId};
use tabref_page::LegacyEngine;

use crate::common::{Chrome, connect_to, deadline, launch, live, open_tab, serve};

static MIRROR_UNAVAILABLE: Once = Once::new();

struct Session {
    connection: CdpConnection,
    tab: TabId,
    _chrome: Chrome,
}

pub(super) struct Page<'a> {
    pub engine: Box<dyn Engine + 'a>,
    pub tab: TabId,
    pub records: bool,
}

fn engine_under_test(
    session: &mut Option<Session>,
    setup: impl FnOnce() -> Session,
    config: EngineConfig,
) -> Option<Page<'_>> {
    match std::env::var("TABREF_ENGINE").as_deref() {
        Ok("mirror") => {
            MIRROR_UNAVAILABLE.call_once(|| eprintln!("mirror engine not available"));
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
                records: false,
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
    if !live() {
        return;
    }
    let mut session = None;
    let setup = || {
        let port = serve(pages);
        let chrome = launch();
        let mut connection = connect_to(&chrome);
        let tab = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/")).target_id;
        Session {
            connection,
            tab,
            _chrome: chrome,
        }
    };
    if let Some(mut page) = engine_under_test(&mut session, setup, config) {
        test(&mut page);
    }
}

impl Page<'_> {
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
}
