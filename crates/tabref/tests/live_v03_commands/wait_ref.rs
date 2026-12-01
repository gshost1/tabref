use super::{harness, live, serve};

#[test]
fn ref_removed_during_wait_keeps_the_engine_stale_ref_code() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button id='save' disabled>Save</button>")]);
    let harness = harness("v03-wait-removed-ref");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    let opened = run(&["open", &format!("http://127.0.0.1:{port}/")]);
    assert!(opened.ok);
    let text = opened.json();
    let (number, _) = text["text"]
        .as_str()
        .unwrap()
        .split_once("[e")
        .unwrap()
        .1
        .split_once(' ')
        .unwrap();
    let reference = format!("e{number}");
    assert!(
        run(&[
            "js",
            "setTimeout(() => document.querySelector('#save').remove(), 1500)"
        ])
        .ok
    );
    let waiting = std::time::Instant::now();
    let refused = run(&[
        "do",
        "--step-timeout",
        "4000",
        &format!("wait {reference} is enabled"),
    ]);
    assert!(!refused.ok);
    assert!(waiting.elapsed() >= std::time::Duration::from_millis(500));
    let reply = refused.json();
    assert_eq!(reply["error"]["code"], "stale_ref", "{reply}");
    assert!(
        reply["text"]
            .as_str()
            .unwrap()
            .starts_with(&format!("error stale_ref: {reference} is gone (was ["))
    );
}
