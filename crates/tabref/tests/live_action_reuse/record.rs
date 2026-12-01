use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Output};

use serde_json::{Value, json};

pub(super) struct Proof {
    name: &'static str,
    mode: &'static str,
    replacements: Vec<(String, &'static str)>,
}

impl Proof {
    pub(super) fn new(name: &'static str, warm: usize, root: &Path, port: u16) -> Self {
        Self {
            name,
            mode: if warm == 0 { "no-daemon" } else { "daemon" },
            replacements: vec![
                (root.display().to_string(), "<scratch>"),
                (format!("127.0.0.1:{port}"), "127.0.0.1:<port>"),
            ],
        }
    }

    pub(super) fn replace(&mut self, value: String, with: &'static str) {
        self.replacements.push((value, with));
    }

    pub(super) fn sample(
        &self,
        name: &str,
        out: &Output,
        methods: &[String],
        attached: [usize; 2],
    ) -> Value {
        let normalize = |bytes: &[u8]| {
            let mut text = String::from_utf8(bytes.to_vec()).unwrap();
            for (value, with) in &self.replacements {
                text = text.replace(value, with);
            }
            for line in text.clone().lines() {
                if line.starts_with("warning: port ")
                    && line.ends_with(
                        "not by a Chrome of this user; tabref attached only because --cdp names it",
                    )
                {
                    text = text.replace(line, "warning: port <proxy> is held by <test process>, not by a Chrome of this user; tabref attached only because --cdp names it");
                }
            }
            if let Ok(json) = serde_json::from_str::<Value>(&text) {
                for warning in [
                    &json["data"]["warnings"],
                    &json["error"]["details"]["warnings"],
                ]
                .into_iter()
                .filter_map(Value::as_array)
                .flatten()
                {
                    if warning.as_str().is_some_and(|warning| {
                        warning.starts_with("port ")
                            && warning.ends_with("not by a Chrome of this user; tabref attached only because --cdp names it")
                    }) {
                        text = text.replace(
                            &serde_json::to_string(warning).unwrap(),
                            r#""port <proxy> is held by <test process>, not by a Chrome of this user; tabref attached only because --cdp names it""#,
                        );
                    }
                }
            }
            if let Ok(json) = serde_json::from_str::<Value>(&text)
                && json["command"] == "wait"
                && let Some(elapsed) = json["data"]["elapsed_ms"].as_u64()
            {
                text = text.replacen(
                    &format!(r#""elapsed_ms":{elapsed},"#),
                    r#""elapsed_ms":"<elapsed>","#,
                    1,
                );
            }
            if let Some((prefix, rest)) = text.split_once("ok after ")
                && let Some((elapsed, suffix)) = rest.split_once(" ms waiting for ")
                && elapsed.parse::<u64>().is_ok()
            {
                text = format!("{prefix}ok after <elapsed> ms waiting for {suffix}");
            }
            if name == "short-value-timeout"
                && let Some((prefix, rest)) =
                    text.split_once("error TIMEOUT (wait_timeout): waited ")
                && let Some((elapsed, suffix)) = rest.split_once(" ms for ")
                && elapsed.parse::<u64>().is_ok()
            {
                text = format!(
                    "{prefix}error TIMEOUT (wait_timeout): waited <elapsed> ms for {suffix}"
                );
            }
            text
        };
        json!({
            "name": name, "stdout": normalize(&out.stdout), "stderr": normalize(&out.stderr),
            "exit": out.status.code(), "cdp": methods, "attached": attached,
        })
    }

    pub(super) fn check(&self, direct: bool, samples: &[Value]) {
        let mut samples = samples.to_vec();
        for sample in &mut samples {
            normalize_screenshot(sample);
        }
        let recording = std::env::var_os("TABREF_RECORD_DIRECT_02").is_some();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "tests/live_action_reuse/fixtures/{}-{}.json",
            self.name, self.mode
        ));
        if recording && direct {
            let data = serde_json::to_string_pretty(&samples).unwrap();
            std::fs::write(&fixture, format!("{data}\n")).unwrap();
        }
        let expected: Vec<Value> =
            serde_json::from_slice(&std::fs::read(&fixture).unwrap()).unwrap();
        assert_eq!(samples.len(), expected.len(), "{}", fixture.display());
        for (mut actual, mut expected) in samples.into_iter().zip(expected) {
            if matches!(
                expected["name"].as_str(),
                Some("hidden-upload" | "hidden-screenshot")
            ) {
                collapse_hidden_polls(&mut actual);
                collapse_hidden_polls(&mut expected);
            }
            assert_eq!(
                actual,
                expected,
                "{}: {}",
                fixture.display(),
                expected["name"]
            );
        }
    }
}

fn normalize_screenshot(sample: &mut Value) {
    if !matches!(
        sample["name"].as_str(),
        Some("page-screenshot" | "short-screenshot")
    ) {
        return;
    }
    let stdout = sample["stdout"].as_str().unwrap();
    let (prefix, facts) = stdout.rsplit_once(" (").unwrap();
    let (geometry, size) = facts
        .strip_suffix(")\n")
        .unwrap()
        .rsplit_once(", ")
        .unwrap();
    let (dimensions, scale) = geometry.split_once(" px").unwrap();
    let (width, height) = dimensions.split_once('x').unwrap();
    assert!(
        [width, height]
            .into_iter()
            .all(|n| n.parse::<u32>().is_ok_and(|n| n > 0))
    );
    let (number, unit) = size.split_once(' ').unwrap();
    assert!(
        number
            .parse::<f64>()
            .is_ok_and(|n| n.is_finite() && n > 0.0)
    );
    assert!(matches!(unit, "bytes" | "KB" | "MB"));
    sample["stdout"] = json!(format!("{prefix} (<width>x<height> px{scale}, <size>)\n"));
}

/// The actionability loop polls until its wall-clock budget expires. Keep
/// the full trace on disk, but compare the poll run without its repeat count.
fn collapse_hidden_polls(sample: &mut Value) {
    let methods = sample["cdp"].as_array_mut().unwrap();
    let Some(start) = methods
        .iter()
        .position(|method| method == "Runtime.callFunctionOn")
    else {
        return;
    };
    let count = methods[start..]
        .iter()
        .take_while(|method| *method == "Runtime.callFunctionOn")
        .count();
    assert!(count > 1, "expected actionability polling");
    methods.drain(start + 1..start + count);
}

#[test]
fn immediate_wait_receipts_normalize_zero_elapsed() {
    let proof = Proof::new("wait", 0, Path::new("/scratch"), 1);
    for (raw, normalized) in [
        (
            "ok after 0 ms waiting for the address to contain \"/ready\"\n",
            "ok after <elapsed> ms waiting for the address to contain \"/ready\"\n",
        ),
        (
            r#"{"command":"wait","data":{"elapsed_ms":0,"now":"visible"}}"#,
            r#"{"command":"wait","data":{"elapsed_ms":"<elapsed>","now":"visible"}}"#,
        ),
    ] {
        let output = Output {
            status: ExitStatus::from_raw(0),
            stdout: raw.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        assert_eq!(
            proof.sample("wait", &output, &[], [0, 0])["stdout"],
            normalized
        );
    }
}
