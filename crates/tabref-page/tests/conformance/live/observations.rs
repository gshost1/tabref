use tabref_core::contract::{Event, SECRET_QUERY_KEYS};

use super::{
    harness::{config, items, run, run_at},
    server,
};

const SILENCE_CHILD: &str = "TABREF_CONFORMANCE_SILENCE_CHILD";

#[test]
fn c18_action_events_exclude_the_predispatch_console_line() {
    run_at(config(), server::url, false, |page| {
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
        assert_eq!(console, ["from click"]);
    });
}

#[test]
fn c24_console_and_request_rings_have_separate_caps() {
    let settings = config();
    let event_cap = settings.event_cap;
    let request_cap = settings.request_cap;
    run_at(settings, server::url, false, |page| {
        let cursor = page.engine.events_since(&page.tab, 0).unwrap().cursor;
        page.eval(&format!(
            "for (let i=0; i<{}; ++i) console.log('ring-' + i); true",
            event_cap + 10
        ));
        let console_slice = page.engine.events_since(&page.tab, cursor).unwrap();
        page.eval(&format!("Promise.all(Array.from({{length:{}}}, (_,i) => fetch('/request?i='+i).then(r => r.text()))).then(() => true)", request_cap + 10));
        let combined = page.engine.events_since(&page.tab, cursor).unwrap();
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

#[test]
fn c25_request_urls_redact_every_secret_query_key() {
    run_at(config(), server::url, false, |page| {
        let keys: Vec<_> = SECRET_QUERY_KEYS
            .iter()
            .flat_map(|key| [key.to_string(), key.to_ascii_uppercase()])
            .collect();
        let query = keys
            .iter()
            .map(|key| format!("{key}=fixture-value"))
            .collect::<Vec<_>>()
            .join("&");
        page.eval(&format!(
            "onRun = () => fetch('/redact?{query}&public=kept#fragment'); true"
        ));
        let outcome = page.click("Run");
        let expected = format!(
            "/redact?{}&public=kept",
            keys.iter()
                .map(|key| format!("{key}=REDACTED"))
                .collect::<Vec<_>>()
                .join("&")
        );
        let observed = outcome.events.iter().find_map(|event| match event {
            Event::Request { url, .. } if url.contains("/redact?") => Some(url),
            _ => None,
        });
        assert!(
            observed.is_some_and(|url| url.ends_with(&expected)),
            "expected a redacted request URL; observed {observed:?}"
        );
    });
}

#[test]
fn c26_engine_does_not_write_stdout_or_stderr() {
    if !crate::common::live() {
        return;
    }
    if std::env::var_os(SILENCE_CHILD).is_some() {
        run(&[("/", "<button>Quiet click</button>")], config(), |page| {
            page.look();
            page.click("Quiet click");
            page.engine.events_since(&page.tab, 0).unwrap();
        });
        return;
    }
    let name = "observations::c26_engine_does_not_write_stdout_or_stderr";
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--color", "never"])
        .env(SILENCE_CHILD, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8(child.stdout).unwrap();
    let stderr = String::from_utf8(child.stderr).unwrap();
    assert!(child.status.success(), "{stdout}\n{stderr}");
    assert!(
        stderr.is_empty() || stderr == "mirror engine not available\n",
        "{stderr}"
    );
    let lines: Vec<_> = stdout.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 3, "{stdout}");
    assert_eq!(lines[0], "running 1 test");
    assert_eq!(lines[1], format!("test {name} ... ok"));
    let duration = lines[2]
        .strip_prefix("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; ")
        .unwrap();
    let (filtered, elapsed) = duration.split_once(" filtered out; finished in ").unwrap();
    assert!(filtered.parse::<u32>().is_ok());
    assert!(
        elapsed
            .strip_suffix('s')
            .is_some_and(|s| s.parse::<f64>().is_ok())
    );
}

#[test]
fn c27_cross_origin_frames_are_captured_and_truncated_per_frame() {
    run_at(
        config(),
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
        false,
        |page| {
            let model = page.look();
            let frame_captured = items(&model.body).iter().any(|item| matches!(item, tabref_core::contract::Item::Text { text, .. } if text.contains("Cross origin marker")));
            page.eval("new Promise(resolve => { const frame = document.createElement('iframe'); frame.width = 900; frame.height = 550; frame.onload = () => resolve(true); frame.srcdoc = '<button>Budget frame marker</button>' + '<p>Overflow item</p>'.repeat(22000); document.body.append(frame); })");
            let model = page.look();
            assert!(
                frame_captured
                    && model
                        .truncated
                        .as_ref()
                        .is_some_and(|truncation| !truncation.frames.is_empty()),
                "cross-origin marker captured: {frame_captured}; frame stats: {:?}; expected per-frame truncation, got {:?}",
                model.frames,
                model.truncated
            );
            assert!(items(&model.body).iter().any(|item| matches!(item, tabref_core::contract::Item::Text { text, .. } if text.contains("Outer marker"))));
        },
    );
}
