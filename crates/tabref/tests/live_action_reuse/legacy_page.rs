//! Re-record direct 0.2 traces: bash scripts/record-legacy-action-fixtures.sh /path/to/direct/tabref

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tabref_core::{RefId, RefMap, RefStore};
use tabref_page::ElementToken;

use super::common::{harness, live, scratch, serve};
use super::proxy::Proxy;
use super::record::Proof;

const CHURN: &str = "for(let i=0;i<360;i++){const f=document.createElement('iframe');document.body.append(f);f.remove();if(i%20===19) await new Promise(r=>setTimeout(r,0));} 'ok'";
const HIDE_THEN_REMOVE: &str = r#"const f = document.querySelector('input[type=file]'); window.oldUpload = f; f.hidden = true; f.getAttribute = function(name) { if (name === 'aria-hidden') queueMicrotask(() => f.remove()); return Element.prototype.getAttribute.call(this, name); }; true"#;
const RESTORE_UPLOAD: &str = r#"const f = window.oldUpload; delete f.getAttribute; f.hidden = false; f.value = ''; document.querySelectorAll('label')[1].append(f); true"#;

fn call(binary: &OsStr, home: &Path, proxy: &Proxy, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(binary)
        .args(["--cdp", &proxy.endpoint, "--timeout", "30000"])
        .args(args)
        .env("TABREF_HOME", home)
        .env_remove("TABREF_REFS")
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
) -> (Output, Vec<String>, [usize; 2]) {
    count(proxy, warm);
    let before = proxy.attached();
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
    (output, trace, [before, proxy.attached()])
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
    let proof = Proof::new("page", warm, &paths.0, port);
    let mut control_images = Vec::new();
    let workloads: &[(&str, &[&str], &str, &str)] = &[
        (
            "wait-url",
            &["wait", "--url", "/ready"],
            "",
            "Target.getTargetInfo",
        ),
        (
            "wait-text",
            &["wait", "--text", "READY"],
            "",
            "Runtime.evaluate",
        ),
        (
            "js",
            &["js", "document.visibilityState"],
            "",
            "Runtime.evaluate",
        ),
        ("batch-js", &["do"], "js 1 + 2\n", "Runtime.evaluate"),
        (
            "page-screenshot",
            &["see", &png],
            "",
            "Page.captureScreenshot",
        ),
        ("churn-first", &["js", CHURN], "", "Runtime.evaluate"),
        ("churn-second", &["js", CHURN], "", "Runtime.evaluate"),
    ];
    for (binary, name) in direct
        .as_deref()
        .into_iter()
        .map(|b| (b, "direct"))
        .chain(candidate_run(candidate))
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
        let mut samples = Vec::new();
        for (index, &(workload, args, input, method)) in workloads.iter().enumerate() {
            let (output, trace, attached) = measure(binary, &home, &proxy, (args, input), warm);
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
            let sample = proof.sample(workload, &output, &trace, attached);
            if name == "direct" {
                control_images.push((sample["stdout"].clone(), image));
            } else if direct.is_some() {
                let (stdout, expected) = &control_images[index];
                assert_eq!(&image, expected, "{args:?}: PNG bytes");
                if !image.is_empty() {
                    assert_eq!(&sample["stdout"], stdout, "{args:?}: screenshot output");
                }
            }
            samples.push(sample);
        }
        proof.check(name == "direct", &samples);
        if warm != 0 {
            checked(
                call(binary, &home, &proxy, &["daemon", "stop"], ""),
                &["daemon", "stop"],
            );
            count(&proxy, 0);
        }
    }
}

fn candidate_run(candidate: &OsStr) -> Option<(&OsStr, &'static str)> {
    std::env::var_os("TABREF_RECORD_DIRECT_02")
        .is_none()
        .then_some((candidate, "candidate"))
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
    let short_field = field.rsplit_once(':').unwrap().1;
    let short_upload = upload.rsplit_once(':').unwrap().1;
    let mut proof = Proof::new("refs", warm, &paths.0, port);
    proof.replace(snapshot.clone(), "<snapshot>");
    proof.replace(map.tab_id.clone(), "<target>");
    let upload_id = RefId::parse(&upload).unwrap();
    let (_, upload_entry) = seed.entry(&upload_id).unwrap();
    let upload_token = ElementToken::parse(&upload_entry.token).unwrap();
    proof.replace(
        format!("DOM node {} no longer exists", upload_token.backend_node_id),
        "DOM node <upload-node> no longer exists",
    );
    if warm != 0 {
        checked(
            call(candidate, seed.base_dir(), &proxy, &["daemon", "stop"], ""),
            &["daemon", "stop"],
        );
        count(&proxy, 0);
    }
    let batch = format!("read {short_field}\n");
    let workloads: &[(&[&str], &str, &str, &str)] = &[
        (
            &["see", "--text", short_field],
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
            &["do", "upload", short_upload, file.to_str().unwrap()],
            "",
            "DOM.setFileInputFiles",
            "upload.txt",
        ),
        (
            &["see", &png, short_field],
            "",
            "Page.captureScreenshot",
            "screenshot",
        ),
    ];
    let mut control_images = Vec::new();
    for (binary, name) in direct
        .as_deref()
        .into_iter()
        .map(|b| (b, "direct"))
        .chain(candidate_run(candidate))
    {
        let store = RefStore::new(paths.0.join(name));
        store.save(&snapshot, &map).unwrap();
        store
            .write_state(&format!("refs-latest-{}", map.tab_id), &snapshot)
            .unwrap();
        checked(
            call(binary, store.base_dir(), &proxy, &["js", "true"], ""),
            &["js"],
        );
        let mut samples = Vec::new();
        let names = [
            "short-field",
            "frame-field",
            "short-batch-read",
            "short-upload",
            "short-screenshot",
        ];
        for (index, &(args, stdin, method, text)) in workloads.iter().enumerate() {
            let (output, trace, attached) =
                measure(binary, store.base_dir(), &proxy, (args, stdin), warm);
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
            let sample = proof.sample(names[index], &output, &trace, attached);
            if name == "direct" {
                control_images.push((sample["stdout"].clone(), image));
            } else if direct.is_some() {
                let (stdout, expected) = &control_images[index];
                assert_eq!(&image, expected, "{args:?}: PNG bytes");
                if !image.is_empty() {
                    assert_eq!(&sample["stdout"], stdout, "{args:?}: screenshot output");
                }
            }
            samples.push(sample);
        }
        let js = |expression| {
            checked(
                call(binary, store.base_dir(), &proxy, &["js", expression], ""),
                &["js"],
            );
        };
        js("document.querySelector('input').checkVisibility = () => false; true");
        let shot_args = workloads[4].0;
        let (hidden, trace, attached) =
            measure(binary, store.base_dir(), &proxy, (shot_args, ""), warm);
        assert_eq!(hidden.status.code(), Some(1));
        assert!(hidden.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&hidden.stderr)
                .lines()
                .last()
                .unwrap(),
            format!(
                "error ACTION_FAILED (element_hidden): {short_field} textfield \"Field\" is hidden (not rendered); open the section, tab or menu that holds it first"
            )
        );
        samples.push(proof.sample("hidden-screenshot", &hidden, &trace, attached));
        js("delete document.querySelector('input').checkVisibility; true");
        js("document.querySelector('input[type=file]').style.display = 'none'; true");
        let (hidden, trace, attached) =
            measure(binary, store.base_dir(), &proxy, (workloads[3].0, ""), warm);
        assert_eq!(hidden.status.code(), Some(1));
        assert!(hidden.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&hidden.stderr)
                .lines()
                .last()
                .unwrap(),
            format!(
                "error ACTION_FAILED (element_hidden): {short_upload} button \"File\" is hidden (display:none); open the section, tab or menu that holds it first"
            )
        );
        samples.push(proof.sample("hidden-upload", &hidden, &trace, attached));
        js("document.querySelector('input[type=file]').style.display = ''; true");
        js(HIDE_THEN_REMOVE);
        let (gone, trace, attached) =
            measure(binary, store.base_dir(), &proxy, (workloads[3].0, ""), warm);
        assert!(!gone.status.success());
        assert!(String::from_utf8_lossy(&gone.stderr).contains("STALE_REF (cdp_node_gone)"));
        assert!(
            trace
                .iter()
                .any(|method| method == "Runtime.callFunctionOn")
        );
        assert!(!trace.iter().any(|method| method == "DOM.setFileInputFiles"));
        samples.push(proof.sample("hidden-then-detached", &gone, &trace, attached));
        js(RESTORE_UPLOAD);
        proof.check(name == "direct", &samples);
        if warm != 0 {
            checked(
                call(binary, store.base_dir(), &proxy, &["daemon", "stop"], ""),
                &["daemon", "stop"],
            );
            count(&proxy, 0);
        }
    }
}
