use serde_json::json;
use tabref_cdp::{CdpConnection, PageSession, activate_target};
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport, LegacyScrollHead};
use tabref_core::contract::{ActOptions, Action, Engine, EngineConfig, Readback, ScrollTo, Target};
use tabref_page::{
    LegacyEngine, ScrollOutcome, ScrollSite, WatchedAction, capture_screenshot, evaluate, png_size,
    press_key,
};

use super::common::{connect_to, deadline, launch, live, open_tab, serve};

const PAGE: &str = r#"<!doctype html><title>Page actions</title>
<body style="margin:0;height:1200px"><p style="margin:0">Waiting</p>
<script>
  document.addEventListener('keydown', e => {
    if (e.key === 'Enter') document.querySelector('p').textContent = 'Pressed Enter';
  });
  window.addEventListener('scroll', () => {
    if (scrollY >= 240 && !document.querySelector('#marker')) {
      const marker = document.createElement('p');
      marker.id = 'marker';
      marker.textContent = 'Stepped marker';
      document.body.append(marker);
    }
  });
</script></body>"#;

fn twins(connection: &mut CdpConnection) -> (PageSession, PageSession) {
    let port = serve(&[("/", PAGE)]);
    let url = format!("http://127.0.0.1:{port}/");
    let first = open_tab(connection, &url);
    let second = open_tab(connection, &url);
    for page in [&first, &second] {
        connection
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": 800, "height": 600, "deviceScaleFactor": 2, "mobile": false }),
                Some(&page.session_id),
                deadline(),
            )
            .unwrap();
    }
    (first, second)
}

#[test]
fn page_press_matches_the_direct_report_without_focusing_an_element() {
    if !live() {
        return;
    }
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let (direct, adapted) = twins(&mut connection);
    let watched = WatchedAction::start(&mut connection, &direct, deadline()).unwrap();
    press_key(&mut connection, &direct, "Enter", deadline()).unwrap();
    let (settle, page) = watched.finish(&mut connection, deadline()).unwrap();
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let acted = engine
        .act(
            &adapted.target_id,
            Target::Page,
            Action::Press {
                key: "Enter".into(),
                in_target: false,
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert_eq!(
        acted.legacy,
        Some(LegacyReport {
            page,
            settle,
            url_before: watched.mark.url,
            ..LegacyReport::default()
        })
    );
    assert_eq!(
        engine
            .eval(
                &adapted.target_id,
                "document.querySelector('p').textContent",
                deadline()
            )
            .unwrap(),
        "Pressed Enter"
    );
}

#[test]
fn stepped_scroll_matches_direct_until_and_end_in_both_directions() {
    if !live() {
        return;
    }
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let (direct, adapted) = twins(&mut connection);
    for (action, delta, until, offset, moved_px, at_end, scroll_head) in [
        (
            ScrollTo::Until {
                text: "Stepped marker".into(),
                dx: 0.0,
                dy: 120.0,
            },
            (0.0, 120.0),
            Some("Stepped marker"),
            240,
            240,
            false,
            LegacyScrollHead {
                steps: 2,
                found: true,
                ..LegacyScrollHead::default()
            },
        ),
        (
            ScrollTo::End { dx: 0.0, dy: -80.0 },
            (0.0, -80.0),
            None,
            0,
            -240,
            true,
            LegacyScrollHead {
                steps: 4,
                end_confirmed: true,
                ..LegacyScrollHead::default()
            },
        ),
    ] {
        activate_target(&mut connection, &direct.target_id, deadline()).unwrap();
        let mut expected = direct_scroll(&mut connection, &direct, delta, until);
        assert_eq!(
            evaluate(&mut connection, &direct, "scrollY", deadline()).unwrap(),
            offset
        );
        activate_target(&mut connection, &adapted.target_id, deadline()).unwrap();
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let result = engine
            .act(
                &adapted.target_id,
                Target::Page,
                Action::Scroll(action),
                ActOptions::default(),
                deadline(),
            )
            .unwrap();
        assert_eq!(
            engine
                .eval(&adapted.target_id, "scrollY", deadline())
                .unwrap(),
            offset
        );
        assert_eq!(
            result.readback,
            Some(Readback::Scroll {
                moved_px,
                at_end,
                site: "page".into()
            })
        );
        let mut report = result.legacy.unwrap();
        if let Some(LegacyReadback::Scroll(actual)) = &mut report.readback {
            actual.quiet_ms = 0;
        }
        expected.quiet_ms = 0;
        assert_eq!(
            report,
            LegacyReport {
                readback: Some(LegacyReadback::Scroll(expected)),
                scroll_head: Some(scroll_head),
                ..LegacyReport::default()
            }
        );
    }
}

fn direct_scroll(
    connection: &mut CdpConnection,
    page: &PageSession,
    delta: (f64, f64),
    until: Option<&str>,
) -> ScrollOutcome {
    let deadline = deadline();
    let site = ScrollSite::Page;
    let mut total = ScrollOutcome::default();
    for _ in 0..60 {
        if until.is_some_and(|text| {
            site.contains_visible_text(connection, page, text, deadline)
                .unwrap()
        }) {
            return total;
        }
        let next = site
            .scroll_loop_step(connection, page, delta, deadline)
            .unwrap();
        let stopped = !next.moved
            && next.at_end
            && next.items == 0
            && !next.grew
            && !next.loading
            && !next.hidden
            && !next.unwatched;
        total = ScrollOutcome {
            first: total.first.or(next.first.clone()),
            last: next.last.clone().or(total.last),
            items: total.items + next.items,
            moved: total.moved || next.moved,
            ..next
        };
        if stopped {
            return total;
        }
    }
    total
}

#[test]
fn screenshot_matches_direct_capture_scale_and_returns_png() {
    if !live() {
        return;
    }
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let (_, page) = twins(&mut connection);
    activate_target(&mut connection, &page.target_id, deadline()).unwrap();
    let expected = capture_screenshot(&mut connection, &page, None, deadline()).unwrap();
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let actual = engine
        .screenshot(&page.target_id, None, deadline())
        .unwrap();
    assert_eq!(expected.device_scale.to_bits(), 2.0f64.to_bits());
    assert_eq!(
        actual.device_scale.to_bits(),
        expected.device_scale.to_bits()
    );
    assert!(png_size(&expected.png).is_some());
    assert!(png_size(&actual.png).is_some());
}
