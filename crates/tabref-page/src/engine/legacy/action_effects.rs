use std::time::Duration;

use tabref_core::AppError;
use tabref_core::contract::legacy::{LegacyLate, LegacyReport};
use tabref_core::contract::{ActOptions, Deadline, Event, redact_url};

use super::LegacyEngine;
use super::events::dialog_event;
use crate::{PageInfo, WatchedAction, follow_late_navigation};

impl LegacyEngine<'_> {
    pub(super) fn action_effects(
        &mut self,
        watched: &WatchedAction,
        report: &mut LegacyReport,
        opts: ActOptions,
        deadline: Deadline,
    ) -> Result<bool, AppError> {
        let page = &watched.session;
        let tab = &page.target_id;
        for dialog in &report.settle.dialogs {
            let owner = dialog["tab"]
                .as_str()
                .map_or_else(|| tab.clone(), str::to_owned);
            self.record_event(&owner, dialog_event(dialog));
        }
        report.new_tab = self.capture_target_events(tab);
        if let Some(opened) = &report.new_tab {
            self.pending_popup_loads.insert(opened.clone());
        }
        let mut navigated = report.settle.navigated;
        if opts.follow_late_navigation
            && !navigated
            && report.new_tab.is_none()
            && !watched.main_frame.is_empty()
        {
            report.late = match follow_late_navigation(
                self.connection,
                page,
                &watched.main_frame,
                Duration::from_millis(60),
                deadline,
            ) {
                Ok(false) => None,
                Ok(true) => {
                    navigated = true;
                    Some(match PageInfo::read(self.connection, tab, deadline) {
                        Ok(info) => LegacyLate::Followed {
                            url: info.url,
                            title: info.title,
                        },
                        Err(error) => LegacyLate::Failed { error },
                    })
                }
                Err(error) => Some(LegacyLate::Failed { error }),
            };
        }
        if !opts.report_navigation_event {
            return Ok(navigated);
        }
        if let Some(LegacyLate::Followed { url, .. }) = &report.late {
            self.record_event(
                tab,
                Event::Navigated {
                    url: redact_url(url),
                },
            );
        } else if navigated || report.settle.same_document {
            let url = if report.late.is_some() {
                None
            } else {
                PageInfo::read(self.connection, tab, deadline)
                    .ok()
                    .map(|info| info.url)
            }
            .unwrap_or_else(|| {
                report
                    .page
                    .as_ref()
                    .map_or(String::new(), |page| page.url.clone())
            });
            self.record_event(
                tab,
                Event::Navigated {
                    url: redact_url(&url),
                },
            );
        }
        Ok(navigated)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tabref_cdp::ScriptedTransport;
    use tabref_core::contract::EngineConfig;

    use super::*;
    use crate::CdpConnection;
    use crate::act::act_fixture::{deadline, session};

    fn watched() -> WatchedAction {
        WatchedAction {
            session: session(),
            main_frame: "F".into(),
            mark: Default::default(),
        }
    }

    #[test]
    fn popup_is_reported_without_attaching_switching_tabs_or_draining_downloads() {
        let transport = ScriptedTransport::new()
            .push_inbound(json!({"method":"Target.targetCreated", "params":{"targetInfo":{
                "targetId":"new","type":"page","openerId":"T"
            }}}))
            .push_inbound(json!({"method":"Browser.downloadWillBegin","params":{
                "guid":"download","frameId":"F","url":"https://example.test/file","suggestedFilename":"file"
            }}));
        let mut connection = CdpConnection::new(transport.boxed());
        connection.poll_pending(deadline()).unwrap();
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        engine.set_current_tab("T".into());
        let mut report = LegacyReport::default();
        assert!(
            !engine
                .action_effects(&watched(), &mut report, ActOptions::default(), deadline())
                .unwrap()
        );
        assert_eq!(report.new_tab.as_deref(), Some("new"));
        assert!(report.late.is_none());
        assert_eq!(engine.current.as_deref(), Some("T"));
        let mut downloads = Vec::new();
        assert!(crate::note_downloads(engine.connection, &mut downloads, deadline()).unwrap());
        assert_eq!(downloads[0].guid, "download");
    }

    #[test]
    fn a_destroyed_popup_does_not_skip_late_follow() {
        assert_late_follow_after_destroyed_popup(true);
        assert_late_follow_after_destroyed_popup(false);
    }

    fn assert_late_follow_after_destroyed_popup(report_navigation_event: bool) {
        let transport = ScriptedTransport::new()
            .push_inbound(
                json!({"method":"Target.targetCreated", "params":{"targetInfo":{
                    "targetId":"new","type":"page","openerId":"T"
                }}}),
            )
            .push_inbound(
                json!({"method":"Page.frameRequestedNavigation", "sessionId":"S",
                "params":{"frameId":"F","disposition":"currentTab"}}),
            )
            .push_inbound(json!({"method":"Page.frameNavigated", "sessionId":"S",
                "params":{"frame":{"id":"F","loaderId":"L2"}}}))
            .push_inbound(
                json!({"method":"Page.domContentEventFired", "sessionId":"S",
                "params":{"timestamp":1}}),
            )
            .push_inbound(json!({"method":"Target.targetDestroyed","params":{"targetId":"new"}}))
            .expect(
                "Target.getTargetInfo",
                json!({"targetInfo":{"url":"https://example.test/next","title":"Next"}}),
            );
        let mut connection = CdpConnection::new(transport.boxed());
        connection.poll_pending(deadline()).unwrap();
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let mut report = LegacyReport::default();
        let opts = ActOptions {
            report_navigation_event,
            ..ActOptions::default()
        };
        assert!(
            engine
                .action_effects(&watched(), &mut report, opts, deadline())
                .unwrap()
        );
        assert_eq!(
            report.late,
            Some(LegacyLate::Followed {
                url: "https://example.test/next".into(),
                title: "Next".into()
            })
        );
        assert!(report.error.is_none());
        let tab = session().target_id;
        assert_eq!(
            engine.events[&tab]
                .since(0)
                .events
                .iter()
                .any(|event| matches!(event, Event::Navigated { .. })),
            report_navigation_event
        );
    }

    #[test]
    fn failure_reading_a_late_destination_only_populates_late() {
        let transport = ScriptedTransport::new()
            .push_inbound(
                json!({"method":"Page.frameRequestedNavigation", "sessionId":"S",
                "params":{"frameId":"F","disposition":"currentTab"}}),
            )
            .push_inbound(json!({"method":"Page.frameNavigated", "sessionId":"S",
                "params":{"frame":{"id":"F","loaderId":"L2"}}}))
            .push_inbound(
                json!({"method":"Page.domContentEventFired", "sessionId":"S",
                "params":{"timestamp":1}}),
            )
            .expect_error("Target.getTargetInfo", -32000, "Target went away");
        let mut connection = CdpConnection::new(transport.boxed());
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let mut report = LegacyReport::default();
        assert!(
            engine
                .action_effects(&watched(), &mut report, ActOptions::default(), deadline())
                .unwrap()
        );
        assert!(matches!(report.late, Some(LegacyLate::Failed { .. })));
        assert!(report.error.is_none());
    }
}
