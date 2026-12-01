use std::time::{Duration, Instant};

use tabref_cdp::{create_background_tab, list_page_targets, navigate_by};
use tabref_core::contract::{
    Deadline, Event, Hit, OpenOutcome, Settle, SettleEnd, TabId, TabInfo, redact_url,
};
use tabref_core::{AppError, ErrorCode};

use super::super::shared::outcomes::millis;
use super::id::hash;
use super::model::model_control;
use super::{LegacyEngine, default_deadline};
use crate::{LoadWatch, PageInfo, SettleScope, settle_load};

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
        let (matches, _) = crate::search_text(&capture.input, text, usize::MAX);
        self.identities
            .entry(tab.clone())
            .or_default()
            .extend(super::snapshot::identities(&capture.ref_order));
        self.tokens
            .entry(tab.clone())
            .or_default()
            .extend(capture.tokens);
        Ok(matches
            .into_iter()
            .enumerate()
            .filter(|(_, hit)| {
                role.is_none_or(|role| {
                    hit.control
                        .as_ref()
                        .is_some_and(|control| control.role.eq_ignore_ascii_case(role))
                })
            })
            .map(|(index, hit)| {
                let token = |control: &crate::Control| {
                    crate::ElementToken::parse(control.ref_text.as_deref()?).ok()
                };
                let control = hit.control.as_ref().and_then(token);
                let expander = hit.expander.as_ref().and_then(token);
                (
                    Hit {
                        hits: hit.hits,
                        section: hit.section,
                        line: hit.line,
                        control: hit.control.map(|control| {
                            model_control(
                                control,
                                hash(&format!("{tab}:search:{text}:{index}:control")),
                            )
                        }),
                        hidden: hit.hidden,
                        expander: hit.expander.map(|control| {
                            model_control(
                                control,
                                hash(&format!("{tab}:search:{text}:{index}:expander")),
                            )
                        }),
                    },
                    control,
                    expander,
                )
            })
            .collect())
    }

    pub(super) fn list_tabs(&mut self) -> Result<Vec<TabInfo>, AppError> {
        Ok(list_page_targets(self.connection, default_deadline()?)?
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
            settle: Settle {
                ms: millis(start.elapsed()),
                end: if deadline.is_expired() {
                    SettleEnd::Deadline
                } else if !loaded {
                    SettleEnd::Capped
                } else if settled.is_some_and(|settled| settled.rendering) {
                    SettleEnd::Busy
                } else {
                    SettleEnd::Quiet
                },
                near_empty: settled.is_some_and(|settled| settled.near_empty),
            },
            events,
        })
    }
}
