use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tabref_core::{RefId, RefMap, RefStore};

use super::common::{harness, live, scratch, serve};
use super::proxy::Proxy;

const CHURN: &str = "for(let i=0;i<360;i++){const f=document.createElement('iframe');document.body.append(f);f.remove();} 'ok'";
const HIDE_THEN_REMOVE: &str = r#"const f = document.querySelector('input[type=file]'); window.oldUpload = f; f.hidden = true; f.getAttribute = function(name) { if (name === 'aria-hidden') queueMicrotask(() => f.remove()); return Element.prototype.getAttribute.call(this, name); }; true"#;
const RESTORE_UPLOAD: &str = r#"const f = window.oldUpload; delete f.getAttribute; f.hidden = false; f.value = ''; document.querySelectorAll('label')[1].append(f); true"#;

fn call(binary: &OsStr, home: &Path, proxy: &Proxy, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(binary)
        .args(["--cdp", &proxy.endpoint, "--timeout", "10000"])
        .args(args)
        .env("TABREF_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn checked(result: Output, args: &[&str]) -> Output {
    assert!(
        result.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    result
}

fn count(proxy: &Proxy, wanted: usize) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while proxy.attached() != wanted && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(proxy.attached(), wanted, "attached page sessions");
}

fn measure(
    binary: &OsStr,
    home: &Path,
    proxy: &Proxy,
    (args, input): (&[&str], &str),
    warm: usize,
) -> (Output, Vec<String>) {
    count(proxy, warm);
    let mark = proxy.mark();
    let output = call(binary, home, proxy, args, input);
    count(proxy, warm);
    let trace = proxy.since(mark);
    let attached = trace
        .iter()
        .filter(|method| *method == "Target.attachToTarget" || *method == "Target.detachFromTarget")
        .map(String::as_str)
        .collect::<Vec<_>>();
    if warm == 0 {
        assert_eq!(attached, ["Target.attachToTarget"], "{args:?}");
    } else {
        assert!(attached.is_empty(), "{args:?}: {attached:?}");
    }
    (output, trace)
}

fn without_elapsed(output: &[u8]) -> Vec<u8> {
    let mut output = output.to_vec();
    let Some(start) = output.windows(9).position(|part| part == b"ok after ") else {
        return output;
    };
    let start = start + 9;
    let digits = output[start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits > 0 && output[start + digits..].starts_with(b" ms waiting for ") {
        output.drain(start..start + digits);
    }
    output
}

#[test]
fn adopted_page_calls_keep_the_direct_trace_and_do_not_leak_during_frame_churn() {
    if !live() {
        return;
    }
    let tabref = harness("legacy-page-trace");
    let proxy = Proxy::new(&tabref.browser);
    let paths = scratch("legacy-page-trace");
    let port = serve(&[("/ready", "<title>Ready</title><p>READY</p>")]);
    let url = format!("http://127.0.0.1:{port}/ready");
    let screenshot = paths.0.join("page.png");
    let png = format!("--png={}", screenshot.display());
    let folder = paths.0.join("downloads");
    let folder = folder.to_str().unwrap();
    let candidate = OsStr::new(env!("CARGO_BIN_EXE_tabref"));
    let direct = std::env::var_os("TABREF_DIRECT_02");
    let warm = usize::from(std::env::var_os("TABREF_NO_DAEMON").is_none_or(|v| v.is_empty()));
    let mut control = Vec::new();
    let workloads: &[(&[&str], &str, &str)] = &[
        (&["wait", "--url", "/ready"], "", "Target.getTargetInfo"),
        (&["wait", "--text", "READY"], "", "Runtime.evaluate"),
        (&["js", "document.visibilityState"], "", "Runtime.evaluate"),
        (&["do"], "js 1 + 2\n", "Runtime.evaluate"),
        (&["see", &png], "", "Page.captureScreenshot"),
        (&["js", CHURN], "", "Runtime.evaluate"),
        (&["js", CHURN], "", "Runtime.evaluate"),
    ];
    for (binary, name) in direct
        .as_deref()
        .into_iter()
        .map(|b| (b, "direct"))
        .chain([(candidate, "candidate")])
    {
        let home = paths.0.join(name);
        checked(
            call(
                binary,
                &home,
                &proxy,
                &["open", "--download-dir", folder, &url],
                "",
            ),
            &["open"],
        );
        count(&proxy, warm);
        for (index, &(args, input, method)) in workloads.iter().enumerate() {
            let (output, trace) = measure(binary, &home, &proxy, (args, input), warm);
            let output = checked(output, args);
            assert!(
                trace.iter().any(|item| item == method),
                "{args:?}: {trace:?}"
            );
            let image = if args == ["see", &png] {
                let image = std::fs::read(&screenshot).unwrap();
                std::fs::remove_file(&screenshot).unwrap();
                image
            } else {
                Vec::new()
            };
            let stdout = if args.first() == Some(&"wait") {
                without_elapsed(&output.stdout)
            } else {
                output.stdout
            };
            let sample = (stdout, output.stderr, output.status, trace, image);
            if name == "direct" {
                control.push(sample);
            } else if direct.is_some() {
                assert_eq!(sample, control[index], "{args:?}");
            }
        }
        if warm != 0 {
            checked(
                call(binary, &home, &proxy, &["daemon", "stop"], ""),
                &["daemon", "stop"],
            );
            count(&proxy, 0);
        }
    }
}

#[test]
fn adopted_field_read_and_upload_keep_the_direct_trace() {
    if !live() {
        return;
    }
    let tabref = harness("legacy-ref-trace");
    let proxy = Proxy::new(&tabref.browser);
    let paths = scratch("legacy-ref-trace");
    let port = serve(&[(
        "/refs",
        "<label>Field <input value=stored></label><label>File <input type=file></label><iframe srcdoc='<label>Inner <input value=framed></label>'></iframe>",
    )]);
    let url = format!("http://127.0.0.1:{port}/refs");
    let file = paths.0.join("upload.txt");
    let screenshot = paths.0.join("element.png");
    let png = format!("--png={}", screenshot.display());
    std::fs::write(&file, b"sample").unwrap();
    let candidate = OsStr::new(env!("CARGO_BIN_EXE_tabref"));
    let direct = std::env::var_os("TABREF_DIRECT_02");
    let warm = usize::from(std::env::var_os("TABREF_NO_DAEMON").is_none_or(|v| v.is_empty()));
    let seed = RefStore::new(paths.0.join("seed"));
    checked(
        call(candidate, seed.base_dir(), &proxy, &["open", &url], ""),
        &["open"],
    );
    checked(
        call(candidate, seed.base_dir(), &proxy, &["snap"], ""),
        &["snap"],
    );
    let snapshot = seed.latest_id().unwrap();
    let map: RefMap = seed.load(&snapshot).unwrap();
    let named = |name| {
        let index = map
            .refs
            .iter()
            .position(|entry| entry.name.as_deref() == Some(name))
            .unwrap();
        RefId::new(&snapshot, u32::try_from(index + 1).unwrap()).to_string()
    };
    let field = named("Field");
    let inner = named("Inner");
    let upload = named("File");
    if warm != 0 {
        checked(
            call(candidate, seed.base_dir(), &proxy, &["daemon", "stop"], ""),
            &["daemon", "stop"],
        );
        count(&proxy, 0);
    }
    let batch = format!("read {field}\n");
    let workloads: &[(&[&str], &str, &str, &str)] = &[
        (
            &["see", "--text", &field],
            "",
            "Runtime.callFunctionOn",
            "stored",
        ),
        (
            &["see", "--text", &inner],
            "",
            "Runtime.callFunctionOn",
            "framed",
        ),
        (&["do"], &batch, "Runtime.callFunctionOn", "stored"),
        (
            &["do", "upload", &upload, file.to_str().unwrap()],
            "",
            "DOM.setFileInputFiles",
            "upload.txt",
        ),
        (
            &["see", &png, &field],
            "",
            "Page.captureScreenshot",
            "screenshot",
        ),
    ];
    let mut control = Vec::new();
    for (binary, name) in direct
        .as_deref()
        .into_iter()
        .map(|b| (b, "direct"))
        .chain([(candidate, "candidate")])
    {
        let store = RefStore::new(paths.0.join(name));
        store.save(&snapshot, &map).unwrap();
        checked(
            call(binary, store.base_dir(), &proxy, &["js", "true"], ""),
            &["js"],
        );
        for (index, &(args, stdin, method, text)) in workloads.iter().enumerate() {
            let (output, trace) = measure(binary, store.base_dir(), &proxy, (args, stdin), warm);
            let output = checked(output, args);
            assert!(
                trace.iter().any(|item| item == method),
                "{args:?}: {trace:?}"
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains(text));
            let image = if args.get(1) == Some(&png.as_str()) {
                let image = std::fs::read(&screenshot).unwrap();
                std::fs::remove_file(&screenshot).unwrap();
                image
            } else {
                Vec::new()
            };
            let sample = (output.stdout, output.stderr, output.status, trace, image);
            if name == "direct" {
                control.push(sample);
            } else if direct.is_some() {
                assert_eq!(sample, control[index], "{args:?}");
            }
        }
        let js = |expression| {
            checked(
                call(binary, store.base_dir(), &proxy, &["js", expression], ""),
                &["js"],
            );
        };
        js("document.querySelector('input').checkVisibility = () => false; true");
        let shot_args = workloads[4].0;
        let hidden = call(binary, store.base_dir(), &proxy, shot_args, "");
        assert_eq!(hidden.status.code(), Some(1));
        assert!(hidden.stdout.is_empty());
        let short = field.rsplit_once(':').unwrap().1;
        assert_eq!(
            String::from_utf8_lossy(&hidden.stderr)
                .lines()
                .last()
                .unwrap(),
            format!(
                "error ACTION_FAILED (element_hidden): {short} textfield \"Field\" is hidden (not rendered); open the section, tab or menu that holds it first"
            )
        );
        if name == "direct" {
            control.push((
                hidden.stdout,
                hidden.stderr,
                hidden.status,
                Vec::new(),
                Vec::new(),
            ));
        } else if direct.is_some() {
            assert_eq!(
                (
                    hidden.stdout,
                    hidden.stderr,
                    hidden.status,
                    Vec::new(),
                    Vec::new()
                ),
                control[workloads.len()],
                "hidden screenshot"
            );
        }
        js("delete document.querySelector('input').checkVisibility; true");
        js(HIDE_THEN_REMOVE);
        let (gone, trace) = measure(binary, store.base_dir(), &proxy, (workloads[3].0, ""), warm);
        assert!(!gone.status.success());
        assert!(String::from_utf8_lossy(&gone.stderr).contains("STALE_REF (cdp_node_gone)"));
        assert!(
            trace
                .iter()
                .any(|method| method == "Runtime.callFunctionOn")
        );
        assert!(!trace.iter().any(|method| method == "DOM.setFileInputFiles"));
        let sample = (gone.stdout, gone.stderr, gone.status, trace, Vec::new());
        if name == "direct" {
            control.push(sample);
        } else if direct.is_some() {
            assert_eq!(sample, control[workloads.len() + 1], "hidden then detached");
        }
        js(RESTORE_UPLOAD);
        if warm != 0 {
            checked(
                call(binary, store.base_dir(), &proxy, &["daemon", "stop"], ""),
                &["daemon", "stop"],
            );
            count(&proxy, 0);
        }
    }
}
