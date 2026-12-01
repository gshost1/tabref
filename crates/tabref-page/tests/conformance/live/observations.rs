use std::process::{Command, Output};

use tabref_core::contract::{EngineConfig, Event, FrameSkipReason, Item, SECRET_QUERY_KEYS};

use super::{
    actions::LEGACY_FAULT_SKIP,
    harness::{MIRROR_NOTICE, SILENCE_CHILD, TIMING_ROWS, TabSetup, config, items, run_at},
    server,
};

fn assert_no_legacy_events(events: &[Event]) {
    assert!(
        events.iter().all(|event| !matches!(
            event,
            Event::Console { .. } | Event::Exception { .. } | Event::Request { .. }
        )),
        "unexpected Legacy console, exception or request events: {events:?}"
    );
}

/// §8 and §10.4: Legacy omits Console, Exception and Request events.
#[test]
fn c18_action_events_exclude_the_predispatch_console_line() {
    run_at(config(), server::url, TabSetup::Background, |page| {
        page.eval("new Promise(resolve => setTimeout(() => { console.log('before dispatch'); onRun = () => console.log('from click'); resolve(true); }, 20))");
        let outcome = page.click("Run");
        let console: Vec<_> = outcome
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Console { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        if page.legacy {
            assert_no_legacy_events(&outcome.events);
        } else {
            assert_eq!(console, ["from click"]);
        }
    });
}

/// §8 and §10.4: Legacy omits Console, Exception and Request events.
#[test]
fn c24_console_and_request_rings_have_separate_caps() {
    let settings = config();
    let event_cap = settings.event_cap;
    let request_cap = settings.request_cap;
    run_at(settings, server::url, TabSetup::Background, |page| {
        let cursor = page.engine.events_since(&page.tab, 0).unwrap().cursor;
        page.eval(&format!(
            "for (let i=0; i<{}; ++i) console.log('ring-' + i); true",
            event_cap + 10
        ));
        let console_slice = page.engine.events_since(&page.tab, cursor).unwrap();
        page.eval(&format!("Promise.all(Array.from({{length:{}}}, (_,i) => fetch('/request?i='+i).then(r => r.text()))).then(() => true)", request_cap + 10));
        let combined = page.engine.events_since(&page.tab, cursor).unwrap();
        if page.legacy {
            for slice in [&console_slice, &combined] {
                assert_no_legacy_events(&slice.events);
                assert_eq!(slice.lost, 0);
            }
            assert!(cursor <= console_slice.cursor && console_slice.cursor <= combined.cursor);
            let tail = page
                .engine
                .events_since(&page.tab, combined.cursor)
                .unwrap();
            assert!(tail.events.is_empty());
            assert_eq!(tail.cursor, combined.cursor);
            assert_eq!(tail.lost, 0);
            return;
        }
        let console: Vec<_> = console_slice
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Console { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        let requests = combined
            .events
            .iter()
            .filter(
                |event| matches!(event, Event::Request { url, .. } if url.contains("/request?i=")),
            )
            .count();
        assert!(
            console
                .iter()
                .cloned()
                .eq((10..event_cap + 10).map(|i| format!("ring-{i}"))),
            "expected {event_cap} console events in order from ring-10; got {} (first {:?}, last {:?}); expected {request_cap} separate requests, got {requests}",
            console.len(),
            console.first(),
            console.last()
        );
        assert_eq!(console_slice.lost, 10);
        assert!(console_slice.cursor > cursor);
        assert!(combined.cursor > console_slice.cursor);
        assert_eq!(requests, request_cap);
        assert_eq!(
            combined
                .events
                .iter()
                .filter(|event| matches!(event, Event::Console { .. }))
                .count(),
            event_cap
        );
        assert!(
            page.engine
                .events_since(&page.tab, combined.cursor)
                .unwrap()
                .events
                .is_empty()
        );
    });
}

/// §8 and §10.4: Legacy exposes navigation events, not Request events.
#[test]
fn c25_request_urls_redact_every_secret_query_key() {
    run_at(config(), server::url, TabSetup::Background, |page| {
        let keys: Vec<_> = SECRET_QUERY_KEYS
            .iter()
            .flat_map(|key| [key.to_string(), key.to_ascii_uppercase()])
            .collect();
        let query = keys
            .iter()
            .map(|key| format!("{key}=fixture-value"))
            .collect::<Vec<_>>()
            .join("&");
        let expected = format!(
            "/redact?{}&public=kept",
            keys.iter()
                .map(|key| format!("{key}=REDACTED"))
                .collect::<Vec<_>>()
                .join("&")
        );
        if page.legacy {
            let origin = page.look().url.trim_end_matches('/').to_owned();
            let url = format!("{origin}/redact?{query}&public=kept#fragment");
            let outcome = page.open(&url);
            assert_no_legacy_events(&outcome.events);
            let mut navigated = false;
            for event in &outcome.events {
                if let Event::Navigated { url } = event {
                    assert_eq!(url, &format!("{origin}{expected}"));
                    navigated = true;
                }
            }
            assert!(navigated, "expected Navigated; got {:?}", outcome.events);
            return;
        }
        page.eval(&format!(
            "onRun = () => fetch('/redact?{query}&public=kept'); true"
        ));
        let outcome = page.click("Run");
        let observed = outcome.events.iter().find_map(|event| match event {
            Event::Request { url, .. } if url.contains("/redact?") => Some(url),
            _ => None,
        });
        assert!(
            observed.is_some_and(|url| url.ends_with(&expected)),
            "expected a redacted request URL; observed {observed:?}"
        );
        page.eval(&format!(
            "onRun = () => {{ location.href = '/redact?{query}&public=kept#fragment'; }}; true"
        ));
        let navigated = page.click("Run");
        assert!(
            navigated
                .events
                .iter()
                .any(|event| matches!(event, Event::Navigated { url } if url.ends_with(&expected))),
            "expected a redacted navigation URL without a fragment; got {:?}",
            navigated.events
        );
    });
}

#[test]
fn c26_engine_does_not_write_stdout_or_stderr() {
    if !crate::common::live() {
        return;
    }
    let executable = std::env::current_exe().unwrap();
    let listing = Command::new(&executable)
        .args(["--list", "--format", "terse"])
        .output()
        .unwrap();
    assert!(
        listing.status.success() && listing.stderr.is_empty(),
        "{listing:?}"
    );
    let listing = std::str::from_utf8(&listing.stdout).unwrap();
    let rows: Vec<_> = listing
        .lines()
        .map(|line| line.strip_suffix(": test").unwrap())
        .collect();
    let self_name = concat!(
        module_path!(),
        "::c26_engine_does_not_write_stdout_or_stderr"
    );
    let self_name = self_name.split_once("::").unwrap().1;
    assert!(rows.len() > 1 && rows.contains(&self_name), "{listing}");
    let mirror_skip = std::env::var("TABREF_ENGINE").as_deref() == Ok("mirror");
    let (timing_rows, other_rows): (Vec<_>, Vec<_>) = rows
        .iter()
        .copied()
        .filter(|&row| row != self_name)
        .partition(|row| {
            ["network::c19_", "network::c20_", "network::c21_"]
                .iter()
                .any(|prefix| row.starts_with(prefix))
        });
    assert_eq!(timing_rows.len(), 3, "{listing}");
    let run_child = |row: &str| {
        let child = Command::new(&executable)
            .args(["--exact", row, "--nocapture", "--color", "never"])
            .env(SILENCE_CHILD, "1")
            .output()
            .unwrap();
        (!only_libtest_output(row, rows.len() - 1, &child, mirror_skip)).then(|| {
            format!(
                "{row} ({}):\nstdout: {:?}\nstderr: {:?}",
                child.status,
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            )
        })
    };
    let mut failures: Vec<_> = other_rows.into_iter().filter_map(run_child).collect();
    {
        let _timing = TIMING_ROWS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        failures.extend(timing_rows.into_iter().filter_map(run_child));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn only_libtest_output(row: &str, filtered: usize, child: &Output, mirror_skip: bool) -> bool {
    let legacy_fault_skip = !mirror_skip
        && row.starts_with("actions::c14_")
        && child.stderr == format!("{row}: {LEGACY_FAULT_SKIP}\n").as_bytes();
    let valid_stderr = child.stderr.is_empty()
        || legacy_fault_skip
        || (mirror_skip && child.stderr == format!("{MIRROR_NOTICE}\n").as_bytes());
    if !valid_stderr {
        return false;
    }
    let Ok(stdout) = std::str::from_utf8(&child.stdout) else {
        return false;
    };
    libtest_stdout(row, filtered, child.status.code(), stdout)
}

/// libtest's whole stdout for one passing row run alone with `--exact`.
#[cfg(feature = "fault-inject")]
pub(super) fn one_passing_test(row: &str, stdout: &str) -> bool {
    stdout
        .split_once("; 0 measured; ")
        .and_then(|(_, rest)| rest.split_once(" filtered out"))
        .and_then(|(filtered, _)| filtered.parse().ok())
        .is_some_and(|filtered| libtest_stdout(row, filtered, Some(0), stdout))
        && stdout.contains(&format!("test {row} ... ok\n"))
}

fn libtest_stdout(row: &str, filtered: usize, code: Option<i32>, stdout: &str) -> bool {
    let Some((prefix, elapsed)) = stdout.split_once("; finished in ") else {
        return false;
    };
    let Some(elapsed) = elapsed.strip_suffix("s\n\n") else {
        return false;
    };
    if elapsed.parse::<f64>().is_err() {
        return false;
    }
    let start = format!("\nrunning 1 test\ntest {row} ... ");
    let end = format!("; 0 measured; {filtered} filtered out");
    match code {
        Some(0) => {
            prefix == format!("{start}ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored{end}")
                || prefix
                    == format!(
                        "{start}ignored, until E3 wires MirrorEngine; P6 removes this ignore\n\ntest result: ok. 0 passed; 0 failed; 1 ignored{end}"
                    )
        }
        Some(101) => {
            prefix
                == format!(
                    "{start}FAILED\n\nfailures:\n\nfailures:\n    {row}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored{end}"
                )
        }
        _ => false,
    }
}

#[test]
fn silence_check_distinguishes_failed_rows_from_extra_stdout() {
    let stdout = "\nrunning 1 test\ntest rows::c01 ... FAILED\n\nfailures:\n\nfailures:\n    rows::c01\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3 filtered out; finished in 0.01s\n\n";
    assert!(libtest_stdout("rows::c01", 3, Some(101), stdout));
    for noise in ["extra output\n", "\n"] {
        assert!(!libtest_stdout(
            "rows::c01",
            3,
            Some(101),
            &format!("{noise}{stdout}")
        ));
    }
}

const FRAME_BUDGET: usize = 200;
const FRAME_PARAGRAPHS: usize = 600;

/// §1: tests pass a small node budget; §10.4: Legacy has no per-frame budget.
#[test]
fn c27_cross_origin_frames_are_captured_and_truncated_per_frame() {
    let config = EngineConfig {
        node_budget_per_frame: FRAME_BUDGET,
        ..config()
    };
    run_at(
        config,
        || {
            let frame = crate::common::serve(&[(
                "/",
                "<p>Cross origin marker</p><button>Frame control</button>",
            )]);
            let outer = format!(
                "<p>Outer marker</p><iframe width='900' height='550' src='http://localhost:{frame}/'></iframe>"
            );
            format!(
                "http://127.0.0.1:{}/",
                crate::common::serve(&[("/", &outer)])
            )
        },
        TabSetup::Background,
        |page| {
            let model = page.look();
            let frame_captured = items(&model.body).iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("Cross origin marker")));
            page.eval(&format!("new Promise(resolve => {{ const frame = document.createElement('iframe'); frame.width = 900; frame.height = 550; frame.onload = () => resolve(true); frame.srcdoc = '<button>Budget frame marker</button>' + Array.from({{length: {FRAME_PARAGRAPHS}}}, (_, i) => `<p>Overflow item ${{i}}</p>`).join(''); document.body.append(frame); }})"));
            let model = page.look();
            assert!(
                frame_captured,
                "missing cross-origin marker; {:?}",
                model.frames
            );
            let model_items = items(&model.body);
            let budget_marker = model_items.iter().any(|item| matches!(item, Item::Control(control) if control.name == "Budget frame marker"));
            let last = format!("Overflow item {}", FRAME_PARAGRAPHS - 1);
            let last_captured = model_items
                .iter()
                .any(|item| matches!(item, Item::Text { text, .. } if text.contains(&last)));
            if page.legacy {
                assert!(model.truncated.is_none(), "{:?}", model.truncated);
                let srcdoc_timed_out = model.frames.skipped.iter().any(|frame| {
                    frame.url == "about:srcdoc" && frame.reason == FrameSkipReason::TimedOut
                });
                assert!(
                    (budget_marker && last_captured) || srcdoc_timed_out,
                    "legacy neither read the whole frame nor skipped it as TimedOut; {:?}",
                    model.frames
                );
            } else {
                assert!(budget_marker, "missing budget frame marker");
                assert!(!last_captured, "budget {FRAME_BUDGET} not applied");
                let srcdoc = page.frame_id("about:srcdoc");
                assert!(
                    model.truncated.as_ref().is_some_and(|truncation| truncation
                        .frames
                        .iter()
                        .any(|frame| frame.frame == srcdoc || frame.frame == "about:srcdoc")),
                    "expected truncation for srcdoc {srcdoc}; {:?}",
                    model.truncated
                );
            }
            assert!(model_items.iter().any(
                |item| matches!(item, Item::Text { text, .. } if text.contains("Outer marker"))
            ));
        },
    );
}
