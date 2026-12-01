use std::time::{Duration, Instant};

use tabref_cdp::{create_background_tab, list_page_targets, navigate_by};
use tabref_core::contract::{
    Deadline, Event, Hit, OpenOutcome, Settle, SettleEnd, TabId, TabInfo, redact_url,
};
use tabref_core::{AppError, ErrorCode};

use super::super::shared::outcomes::millis;
use super::LegacyEngine;
use crate::{LoadSettle, LoadWatch, PageInfo, SettleScope, settle_load};

type SearchHit = (
    Hit,
    Option<crate::ElementToken>,
    Option<crate::ElementToken>,
);

impl LegacyEngine<'_> {
    pub(super) fn search_page(
        &mut self,
        tab: &TabId,
        text: &str,
        role: Option<&str>,
        deadline: Deadline,
    ) -> Result<Vec<Hit>, AppError> {
        Ok(self
            .search_hits(tab, (text, role), deadline, false)?
            .into_iter()
            .map(|(hit, _, _)| hit)
            .collect())
    }

    pub(in crate::engine) fn search_with_tokens(
        &mut self,
        tab: &TabId,
        text: &str,
        role: Option<&str>,
        deadline: Deadline,
    ) -> Result<Vec<SearchHit>, AppError> {
        self.search_hits(tab, (text, role), deadline, true)
    }

    fn search_hits(
        &mut self,
        tab: &TabId,
        (text, role): (&str, Option<&str>),
        deadline: Deadline,
        mask_passwords: bool,
    ) -> Result<Vec<SearchHit>, AppError> {
        let mut capture = self.capture(tab, deadline)?;
        if mask_passwords {
            super::super::mirror::password::mask_capture(&mut capture.input);
        }
        let loaders = self.read_loaders(&capture, deadline);
        let hits = super::search::hits(
            &capture.input,
            (&loaders, &mut capture.tokens),
            &capture.snapshot.tree,
            text,
            (role, mask_passwords),
        );
        self.identities
            .entry(tab.clone())
            .or_default()
            .extend(super::snapshot::identities(&capture.ref_order));
        self.tokens
            .entry(tab.clone())
            .or_default()
            .extend(capture.tokens);
        let token = |id| self.tokens.get(tab)?.get(&id).cloned();
        Ok(hits
            .into_iter()
            .map(|hit| {
                let control = hit.control.as_ref().and_then(|control| token(control.id));
                let expander = hit.expander.as_ref().and_then(|control| token(control.id));
                (hit, control, expander)
            })
            .collect())
    }

    pub(super) fn list_tabs(&mut self, deadline: Deadline) -> Result<Vec<TabInfo>, AppError> {
        while let Some(tab) = self.pending_popup_loads.iter().next().cloned() {
            if let Err(error) = self.attach(&tab, deadline) {
                self.pending_popup_loads.remove(&tab);
                if !tabref_cdp::is_target_gone(&error) && !tabref_cdp::is_protocol_error(&error) {
                    return Err(error);
                }
            }
        }
        Ok(list_page_targets(self.connection, deadline)?
            .into_iter()
            .enumerate()
            .map(|(index, page)| TabInfo {
                id: page.target_id,
                index,
                url: page.url,
                title: page.title,
            })
            .collect())
    }

    pub(super) fn open_page(
        &mut self,
        url: &str,
        new_tab: bool,
        deadline: Deadline,
    ) -> Result<OpenOutcome, AppError> {
        let start = Instant::now();
        let tab = if new_tab {
            create_background_tab(self.connection, "about:blank", deadline)?
        } else if let Some(tab) = &self.current {
            tab.clone()
        } else {
            list_page_targets(self.connection, deadline)?
                .into_iter()
                .next()
                .map(|page| page.target_id)
                .ok_or_else(|| AppError::new(ErrorCode::WindowNotFound, "No page tab is open"))?
        };
        let cursor = self.event_cursor(&tab);
        let page = self.attach(&tab, deadline)?;
        self.enable_action_downloads(deadline)?;
        let mut watch = LoadWatch::start(self.connection, &page, deadline).ok();
        let remaining = deadline.remaining_ms();
        let load = remaining * 3 / 4;
        let commit = remaining.saturating_sub(1_000).max(load);
        let navigated = navigate_by(
            self.connection,
            &page,
            url,
            deadline.capped(Duration::from_millis(commit)),
            deadline.capped(Duration::from_millis(load)),
        );
        let loaded = navigated.is_ok();
        let settled = if loaded {
            watch.take().map(|watch| {
                settle_load(
                    self.connection,
                    watch,
                    deadline,
                    SettleScope {
                        plain: false,
                        reserve: Duration::from_millis(1_000),
                    },
                )
            })
        } else {
            if let Some(watch) = watch.take() {
                watch.stop(self.connection, deadline);
            }
            if let Err(error) = navigated
                && error.kind() != Some("cdp_load_timeout")
            {
                return Err(error);
            }
            None
        };
        let info = PageInfo::read(self.connection, &tab, deadline)?;
        if new_tab {
            self.record_event(
                &tab,
                Event::TabOpened {
                    tab: tab.clone(),
                    url: redact_url(&info.url),
                    opener: None,
                },
            );
        }
        self.capture_target_events(&tab);
        self.record_event(
            &tab,
            Event::Navigated {
                url: redact_url(&info.url),
            },
        );
        let events = self
            .events
            .get(&tab)
            .map_or_else(Vec::new, |events| events.since(cursor).events);
        Ok(OpenOutcome {
            tab,
            url: info.url,
            title: info.title,
            settle: open_settle(start.elapsed(), deadline.is_expired(), loaded, settled),
            events,
        })
    }
}

fn open_settle(
    elapsed: Duration,
    expired: bool,
    loaded: bool,
    settled: Option<LoadSettle>,
) -> Settle {
    Settle {
        ms: millis(elapsed),
        end: if expired {
            SettleEnd::Deadline
        } else if !loaded {
            SettleEnd::Capped
        } else {
            SettleEnd::Quiet
        },
        near_empty: settled.is_some_and(|load| load.near_empty || load.still_rendering()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tabref_cdp::{CdpTransport, ScriptedTransport};
    use tabref_core::contract::{Engine, EngineConfig};

    use super::*;
    use crate::CdpConnection;

    struct DeadlineCheckedTransport(ScriptedTransport, Deadline);

    impl CdpTransport for DeadlineCheckedTransport {
        fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
            assert_eq!(deadline, self.1);
            self.0.send_text(text, deadline)
        }

        fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
            assert_eq!(deadline, self.1);
            self.0.receive_text(deadline)
        }
    }

    #[test]
    fn tabs_keep_browser_order_and_ids_and_use_the_callers_deadline() {
        let transport = ScriptedTransport::new().expect(
            "Target.getTargets",
            json!({
                "targetInfos": [
                    {"type":"page","targetId":"Z","url":"https://example.org/z","title":"Last"},
                    {"type":"worker","targetId":"W","url":"https://example.org/w","title":"Worker"},
                    {"type":"page","targetId":"A","url":"https://example.org/a","title":"First"}
                ]
            }),
        );
        let deadline = Deadline::after(1_000).unwrap();
        let mut connection =
            CdpConnection::new(Box::new(DeadlineCheckedTransport(transport, deadline)));
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tabs = engine.tabs(deadline).unwrap();
        assert_eq!(
            tabs.iter()
                .map(|tab| (tab.index, tab.id.as_str()))
                .collect::<Vec<_>>(),
            [(0, "Z"), (1, "A")]
        );
    }

    #[test]
    fn still_rendering_sets_near_empty_without_making_open_busy() {
        let waited = Duration::from_millis(1_500);
        let load = LoadSettle {
            settled: false,
            near_empty: true,
            rendering: true,
            navigated: false,
            waited,
        };
        let settle = open_settle(waited, false, true, Some(load));
        assert!(matches!(settle.end, SettleEnd::Quiet));
        assert!(settle.near_empty);
    }

    #[test]
    fn unfinished_navigation_at_the_load_cap_is_capped() {
        let settle = open_settle(Duration::from_secs(1), false, false, None);
        assert!(matches!(settle.end, SettleEnd::Capped));
        assert!(!settle.near_empty);
    }
}
