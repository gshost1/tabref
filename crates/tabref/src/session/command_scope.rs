use tabref_core::{AppError, Deadline};

use super::Session;
use super::session_options::SessionOptions;
use super::tab_claim::TabClaim;
use crate::cli::OutputFormat;

/// What a session knows only for the command it runs now: the deadline, the
/// tab the command settled on, the tab `--tab` asked for, and, inside the
/// daemon, the command's claim on the tabs it touches and the standard
/// input its client sent. A daemon session
/// starts a new scope for every command it serves.
#[derive(Debug)]
pub(crate) struct CommandScope {
    pub(crate) deadline: Deadline,
    pub(crate) format: OutputFormat,
    pub(crate) tab: Option<String>,
    pub(crate) tab_hint: Option<String>,
    pub(crate) claim: Option<TabClaim>,
    pub(crate) stdin: Option<String>,
    pub(super) saved_order: Option<String>,
    pub(super) remembered_tab: Option<Option<String>>,
}

impl CommandScope {
    pub(crate) fn new(options: &SessionOptions, claim: Option<TabClaim>) -> Result<Self, AppError> {
        Ok(Self {
            deadline: Deadline::after(options.timeout_ms)?,
            format: options.format,
            tab: None,
            tab_hint: options.tab.clone(),
            claim,
            stdin: options.stdin.clone(),
            saved_order: None,
            remembered_tab: None,
        })
    }

    /// Holds `tab` for one call if no other daemon command holds it, without
    /// waiting: `Some(true)` when taken now (release it with
    /// [`release_tab`](Self::release_tab) after the call), `Some(false)`
    /// when this command held it already or runs outside the daemon,
    /// `None` when another command holds it.
    pub(crate) fn try_hold(&self, tab: &str) -> Option<bool> {
        match &self.claim {
            Some(claim) => claim.try_hold(tab),
            None => Some(false),
        }
    }

    /// Releases a hold [`try_hold`](Self::try_hold) took.
    pub(crate) fn release_tab(&self, tab: &str) {
        if let Some(claim) = &self.claim {
            claim.release_tab(tab);
        }
    }

    /// Claims `tab` for this command when it runs in the daemon.
    pub(crate) fn claim(&self, tab: &str) -> Result<(), AppError> {
        match &self.claim {
            Some(claim) => claim.claim(tab, self.deadline),
            None => Ok(()),
        }
    }
}

impl Session {
    pub(crate) fn with_step_deadline<R>(
        &mut self,
        deadline: Deadline,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = std::mem::replace(&mut self.scope.deadline, deadline);
        let result = run(self);
        self.scope.deadline = previous;
        result
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tabref_cdp::{BrowserEndpoint, CdpConnection, CdpTransport, EndpointSource, WebSocketUrl};
    use tabref_core::RefStore;

    use super::*;
    use crate::commands::do_batch;
    use crate::session::reached_browser::ReachedBrowser;

    struct SlowPage(Arc<Mutex<Vec<Deadline>>>);

    impl CdpTransport for SlowPage {
        fn send_text(&mut self, _text: &str, deadline: Deadline) -> Result<(), AppError> {
            self.0.lock().unwrap().push(deadline);
            Err(deadline.timeout_error())
        }

        fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
            Err(deadline.timeout_error())
        }
    }

    #[test]
    fn v03_reuses_tab_state_within_a_command_and_reloads_it_for_the_next() {
        let options = SessionOptions {
            format: OutputFormat::V03,
            timeout_ms: 1_000,
            ..SessionOptions::default()
        };
        let mut session = Session {
            connection: CdpConnection::new(Box::new(SlowPage(Default::default()))),
            browser: ReachedBrowser {
                endpoint: BrowserEndpoint {
                    websocket_url: WebSocketUrl::loopback(9222, "/devtools/browser/test").unwrap(),
                    source: EndpointSource::JsonVersion,
                    product: None,
                    user_agent: None,
                },
                launched: false,
            },
            store: RefStore::new(std::env::temp_dir().join(tabref_core::new_snapshot_id())),
            attached: Default::default(),
            scope: CommandScope::new(&options, None).unwrap(),
            warning: None,
            choice: None,
            captures: None,
            started_headless_profile: false,
        };
        assert_eq!(session.saved_tab_order(), "");
        assert_eq!(session.remembered_tab(), None);
        let key = session.tab_state_name();
        session.store.write_state("tab-order-9222", "A\nB").unwrap();
        session.store.write_state(&key, "A").unwrap();
        assert_eq!(session.saved_tab_order(), "");
        assert_eq!(session.remembered_tab(), None);
        session.use_tab("B").unwrap();
        assert_eq!(session.remembered_tab().as_deref(), Some("B"));
        session.forget_tab();
        assert_eq!(session.remembered_tab(), None);

        session.store.write_state(&key, "A").unwrap();
        session.scope = CommandScope::new(&options, None).unwrap();
        assert_eq!(session.saved_tab_order(), "A\nB");
        assert_eq!(session.remembered_tab().as_deref(), Some("A"));
    }

    #[test]
    fn batch_see_uses_the_step_deadline_for_reads_and_failure_reports() {
        for source in [
            "see",
            "see --full",
            "see --find Save",
            "see --find Save --role button",
            "see --text",
            "see --text --section Summary",
        ] {
            let used = Arc::new(Mutex::new(Vec::new()));
            let options = SessionOptions {
                timeout_ms: 120_000,
                ..SessionOptions::default()
            };
            let scope = CommandScope::new(&options, None).unwrap();
            let batch_deadline = scope.deadline;
            let mut session = Session {
                connection: CdpConnection::new(Box::new(SlowPage(Arc::clone(&used)))),
                browser: ReachedBrowser {
                    endpoint: BrowserEndpoint {
                        websocket_url: WebSocketUrl::loopback(9222, "/devtools/browser/test")
                            .unwrap(),
                        source: EndpointSource::JsonVersion,
                        product: None,
                        user_agent: None,
                    },
                    launched: false,
                },
                store: RefStore::new(std::env::temp_dir().join(tabref_core::new_snapshot_id())),
                attached: Default::default(),
                scope,
                warning: None,
                choice: None,
                captures: None,
                started_headless_profile: false,
            };
            assert!(
                do_batch::run(&mut session, Some(source), 300).is_err(),
                "{source}"
            );
            let used = used.lock().unwrap();
            assert_eq!(used.len(), 2, "{source}");
            assert_eq!(used[0], used[1], "{source}");
            assert_ne!(used[0], batch_deadline, "{source}");
            assert!(
                used[0].remaining() <= Duration::from_millis(300),
                "{source}"
            );
            assert_eq!(session.deadline(), batch_deadline, "{source}");
        }
    }
}
