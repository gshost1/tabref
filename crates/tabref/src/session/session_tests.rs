use tabref_cdp::{BrowserEndpoint, CdpConnection, EndpointSource, PageSession, WebSocketUrl};
use tabref_core::{AppError, Deadline, ErrorCode, RefStore};

use super::{AttachedTab, CommandScope, FocusState, ReachedBrowser, Session, failed_method};

impl Session {
    pub(crate) fn with_scripted_page(
        connection: CdpConnection,
        store: RefStore,
        page: PageSession,
        deadline: Deadline,
    ) -> Self {
        let tab = page.target_id.clone();
        Self {
            connection,
            browser: ReachedBrowser {
                endpoint: BrowserEndpoint {
                    websocket_url: WebSocketUrl::loopback(9222, "/devtools/browser/test").unwrap(),
                    source: EndpointSource::JsonVersion,
                    product: None,
                    user_agent: None,
                },
                launched: false,
            },
            store,
            attached: [(
                tab.clone(),
                AttachedTab {
                    session: page,
                    focus: FocusState::Off,
                },
            )]
            .into(),
            scope: CommandScope {
                deadline,
                format: crate::cli::OutputFormat::V02,
                tab: Some(tab),
                tab_hint: None,
                claim: None,
                stdin: None,
                saved_order: None,
                remembered_tab: None,
            },
            warning: None,
            choice: None,
            captures: None,
            started_headless_profile: false,
        }
    }
}

#[test]
fn a_refused_follow_up_is_named_not_the_attach() {
    let refused = AppError::new(ErrorCode::ActionFailed, "DevTools rejected 'Page.enable'")
        .with_details(serde_json::json!({ "kind": "cdp_protocol_error", "method": "Page.enable" }));
    let bare = AppError::new(ErrorCode::ActionFailed, "no details");

    assert_eq!(failed_method(&refused), "Page.enable");
    assert_eq!(failed_method(&bare), "Target.attachToTarget");
}
