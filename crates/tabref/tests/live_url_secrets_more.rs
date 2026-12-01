//! Live runs for the address secrets a review of the first redaction
//! found: titles Chrome unescaped, broader and array-style keys, secret
//! fragments, `user:password@`, dialog and skipped-frame addresses,
//! download addresses, the stale-ref error's tab title and `goto` echoes.
//! Every secret holds `LEAK`, which no output may print. Opt-in:
//! `TABREF_LIVE=1 cargo test -p tabref --test live_url_secrets_more`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};

use common::{Harness, Run, harness, live, scratch};

const MARK: &str = "LEAK";

const UNTITLED: &str = "<!doctype html><p>Plain</p>";
const ALERT: &str = r#"<!doctype html><button onclick="alert('hi')">Alert</button>"#;
const MANY: &str = "<!doctype html><button>One</button><button>Two</button><button>Three</button>";
const DOWNLOADS: &str = r#"<!doctype html><title>Exports</title>
<a href="/dl?X-Amz-Signature=LEAK6s&X-Amz-Security-Token=LEAK6t&ok=1">Get</a>"#;

fn page(path: &str) -> Option<String> {
    let body = match path {
        "/untitled" | "/un%20titled" | "/caf%C3%A9" => UNTITLED.to_owned(),
        "/alert" => ALERT.to_owned(),
        "/many" => MANY.to_owned(),
        "/downloads" => DOWNLOADS.to_owned(),
        "/frames" => r#"<!doctype html><title>Frames</title><p>Outer</p>
<iframe src="/untitled?code=LEAK2f&x=1" width="1" height="1"></iframe>"#
            .to_owned(),
        _ => return None,
    };
    Some(body)
}

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    port
}

fn answer(mut stream: TcpStream) {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&chunk[..read]),
        }
    }
    let head = String::from_utf8_lossy(&request).into_owned();
    let target = head.split_whitespace().nth(1).unwrap_or("/");
    let path = target.split(['?', '#']).next().unwrap_or("/");
    let (kind, extra, body) = if path == "/dl" {
        (
            "text/csv",
            "Content-Disposition: attachment; filename=\"report.csv\"\r\n",
            "name,price\nHoodie,62.00\n".to_owned(),
        )
    } else {
        match page(path) {
            Some(body) => ("text/html; charset=utf-8", "", body),
            None => ("text/html", "", "<!doctype html><title>404</title>".into()),
        }
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

fn site(name: &str) -> (Harness, String) {
    let port = serve();
    (harness(name), format!("http://127.0.0.1:{port}"))
}

fn printed(run: &Run) -> String {
    format!("{}\n{}", run.stdout, run.stderr)
}

fn clean(what: &str, run: &Run) -> String {
    let text = printed(run);
    assert!(!text.contains(MARK), "{what} printed a secret:\n{text}");
    text
}

fn redacted(what: &str, run: &Run) -> String {
    let text = clean(what, run);
    assert!(
        text.contains("REDACTED"),
        "{what} redacted nothing:\n{text}"
    );
    text
}

fn header_and_tabs(tabref: &Harness, url: &str, what: &str) {
    redacted(&format!("{what}: open"), &tabref.ok(&["open", url]));
    redacted(
        &format!("{what}: open --json"),
        &tabref.ok(&["--json", "open", url]),
    );
    redacted(&format!("{what}: snap"), &tabref.ok(&["snap"]));
    redacted(&format!("{what}: tabs"), &tabref.ok(&["tabs"]));
    redacted(
        &format!("{what}: tabs --json"),
        &tabref.ok(&["--json", "tabs"]),
    );
}

fn short(tabref: &Harness, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_tabref"))
        .args(["--cdp", &tabref.browser.port.to_string()])
        .args(["--timeout", "30000"])
        .args(args)
        .env("TABREF_HOME", &tabref.home)
        .env("TABREF_REFS", "short")
        .output()
        .unwrap();
    Run {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn batch(tabref: &Harness, steps: &str) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tabref"))
        .args(["--cdp", &tabref.browser.port.to_string()])
        .args(["--timeout", "30000", "--json", "do"])
        .env("TABREF_HOME", &tabref.home)
        .env("TABREF_REFS", "long")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(steps.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    Run {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[test]
fn an_untitled_page_whose_title_chrome_unescaped_never_prints_the_secret() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f5");
    header_and_tabs(
        &tabref,
        &format!("{base}/untitled?token=a%20b%2FLEAK5a&x=%C3%A9"),
        "escaped value",
    );
    header_and_tabs(
        &tabref,
        &format!("{base}/un%20titled?code=LEAK5b&x=1"),
        "escaped path",
    );
    header_and_tabs(
        &tabref,
        &format!("{base}/caf%C3%A9?sig=LEAK5c"),
        "non-ASCII path",
    );
}

#[test]
fn broader_and_array_style_keys_are_redacted() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f6-f9");
    header_and_tabs(
        &tabref,
        &format!(
            "{base}/untitled?apiKey=LEAK6a&X-Goog-Signature=LEAK6b&csrf_token=LEAK6c&oobCode=LEAK6d&jwt=LEAK6e&page=2"
        ),
        "broader keys",
    );
    header_and_tabs(
        &tabref,
        &format!(
            "{base}/untitled?token[]=LEAK9a&auth[token]=LEAK9b&user%5Bpassword%5D=LEAK9c&user[name]=ok"
        ),
        "array keys",
    );
}

#[test]
fn a_presigned_download_address_is_redacted() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-download");
    let outside = scratch("url-secrets-download");
    let folder = outside.0.join("saved");
    tabref.ok(&[
        "open",
        "--download-dir",
        folder.to_str().unwrap(),
        &format!("{base}/downloads"),
    ]);
    let run = tabref.ok(&["--json", "click", "Get"]);
    redacted("download click --json", &run);
    let url = run.json()["data"]["downloads"][0]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        url.ends_with("/dl?X-Amz-Signature=REDACTED&X-Amz-Security-Token=REDACTED&ok=1"),
        "{url}"
    );
}

#[test]
fn a_secret_fragment_is_dropped() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f7");
    for url in [
        format!("{base}/untitled?x=1#code=LEAK7a&state=1"),
        format!("{base}/untitled?x=1#/cb?code=LEAK7b"),
        format!("{base}/untitled?x=1#/reset?key=LEAK7c"),
    ] {
        for args in [
            vec!["open", url.as_str()],
            vec!["--json", "open", url.as_str()],
            vec!["tabs"],
            vec!["--json", "tabs"],
        ] {
            clean(&format!("{args:?}"), &tabref.ok(&args));
        }
    }
}

#[test]
fn userinfo_is_redacted() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f8");
    let url = base.replacen("http://", "http://user:LEAK8@", 1) + "/untitled?x=2";
    let open = tabref.ok(&["open", &url]);
    let text = clean("open", &open);
    assert!(text.contains("http://REDACTED@127.0.0.1:"), "{text}");
    clean("tabs", &tabref.ok(&["tabs"]));
    clean("tabs --json", &tabref.ok(&["--json", "tabs"]));
    clean("open --json", &tabref.ok(&["--json", "open", &url]));
}

#[test]
fn a_dialog_address_is_redacted() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f1");
    tabref.ok(&["open", &format!("{base}/alert?code=LEAK1")]);
    let run = tabref.ok(&["--json", "click", "Alert"]);
    redacted("click --json with a dialog", &run);
    let url = run.json()["data"]["dialogs"][0]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(url.ends_with("/alert?code=REDACTED"), "{url}");
    tabref.ok(&["open", &format!("{base}/alert?code=LEAK1")]);
    clean("click with a dialog", &tabref.ok(&["click", "Alert"]));
}

#[test]
fn a_skipped_frame_address_is_redacted() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f2");
    let open = tabref.ok(&["--json", "open", &format!("{base}/frames")]);
    let text = clean("open --json with a tiny frame", &open);
    let frames = open.json()["data"]["skipped_frames"].clone();
    assert!(
        frames.to_string().contains("code=REDACTED"),
        "{frames}\n{text}"
    );
    clean("snap --json", &tabref.ok(&["--json", "snap"]));
}

#[test]
fn the_stale_ref_error_names_the_other_tab_without_its_secret() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f3");
    short(&tabref, &["open", &format!("{base}/many?token=LEAK3")]);
    short(&tabref, &["open", "--new-tab", &format!("{base}/alert")]);
    let stale = short(&tabref, &["click", "e2"]);
    assert!(!stale.ok, "{}", printed(&stale));
    let text = redacted("stale ref in another tab", &stale);
    assert!(text.contains("belongs to tab [0]"), "{text}");
}

#[test]
fn a_goto_step_never_echoes_the_secret() {
    if !live() {
        return;
    }
    let (tabref, base) = site("url-secrets-f4");
    let run = batch(&tabref, &format!("goto {base}/untitled?code=LEAK4a\n"));
    assert!(run.ok, "{}", printed(&run));
    let text = redacted("do goto", &run);
    assert!(text.contains("goto http://127.0.0.1:"), "{text}");
    let failing = batch(&tabref, "goto http://127.0.0.1:1/x?code=LEAK4b\n");
    assert!(!failing.ok, "{}", printed(&failing));
    let error = failing.json()["error"].clone();
    let message = error["message"].as_str().unwrap_or_default().to_owned();
    assert!(!message.contains(MARK), "{message}");
    assert!(
        message.contains("goto http://127.0.0.1:1/x?code=REDACTED"),
        "{message}"
    );
}
