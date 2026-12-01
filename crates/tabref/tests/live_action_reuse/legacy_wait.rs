use super::*;

#[test]
fn adopted_present_ref_wait_keeps_the_direct_trace() {
    if !live() {
        return;
    }
    let tabref = harness("legacy-wait-trace");
    let proxy = Proxy::new(&tabref.browser);
    let paths = scratch("legacy-wait-trace");
    let port = serve(&[(
        "/wait",
        "<label>Field <input value=ready></label><label>Password <input type=password value=hidden-test-value></label><button id=drift>Before</button>",
    )]);
    let url = format!("http://127.0.0.1:{port}/wait");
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
    let index = map
        .refs
        .iter()
        .position(|entry| entry.name.as_deref() == Some("Field"))
        .unwrap();
    let full = RefId::new(&snapshot, u32::try_from(index + 1).unwrap()).to_string();
    let short = full.rsplit_once(':').unwrap().1;
    let at_short = format!("@{short}");
    let short_for = |name| {
        let index = map
            .refs
            .iter()
            .position(|entry| entry.name.as_deref() == Some(name))
            .unwrap();
        format!("e{}", index + 1)
    };
    let password = short_for("Password");
    let drift = short_for("Before");
    let batch = format!("expect {short} is value=ready\n");
    let mut proof = Proof::new("wait", warm, &paths.0, port);
    proof.replace(snapshot.clone(), "<snapshot>");
    let password_node = map
        .refs
        .iter()
        .find(|entry| entry.name.as_deref() == Some("Password"))
        .map(|entry| ElementToken::parse(&entry.token).unwrap().backend_node_id)
        .unwrap();
    proof.replace(format!("DOM node {password_node} is"), "DOM node <node> is");
    if warm != 0 {
        checked(
            call(candidate, seed.base_dir(), &proxy, &["daemon", "stop"], ""),
            &["daemon", "stop"],
        );
        count(&proxy, 0);
    }
    let workloads: &[(&str, &[&str], &str, bool)] = &[
        (
            "short-visible",
            &["wait", "--ref", short, "--state", "visible"],
            "",
            true,
        ),
        (
            "full-enabled",
            &["wait", "--ref", &full, "--state", "enabled"],
            "",
            true,
        ),
        (
            "json-tab-visible",
            &[
                "--json",
                "--tab",
                &map.tab_id,
                "wait",
                "--ref",
                short,
                "--state",
                "visible",
            ],
            "",
            true,
        ),
        (
            "password-value",
            &[
                "--json",
                "wait",
                "--ref",
                &password,
                "--state",
                "value=hidden-test-value",
            ],
            "",
            false,
        ),
        ("batch-ready", &["--timeout", "1400", "do"], &batch, true),
        (
            "short-value-timeout",
            &[
                "--timeout",
                "1400",
                "wait",
                "--ref",
                &at_short,
                "--state",
                "value=other",
            ],
            "",
            false,
        ),
        (
            "drifted",
            &["wait", "--ref", &drift, "--state", "enabled"],
            "",
            false,
        ),
    ];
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
            call(
                binary,
                store.base_dir(),
                &proxy,
                &[
                    "js",
                    "document.getElementById('drift').textContent = 'After'; true",
                ],
                "",
            ),
            &["js"],
        );
        let mut samples = Vec::new();
        for &(workload, args, stdin, succeeds) in workloads {
            let (output, trace, attached) =
                measure(binary, store.base_dir(), &proxy, (args, stdin), warm);
            assert_eq!(output.status.success(), succeeds, "{args:?}: {output:?}");
            assert!(
                workload == "drifted"
                    || trace
                        .iter()
                        .any(|method| method == "Runtime.callFunctionOn"),
                "{args:?}: {output:?}; {trace:?}"
            );
            if workload == "password-value" {
                assert!(!String::from_utf8_lossy(&output.stdout).contains("hidden-test-value"));
                assert!(!String::from_utf8_lossy(&output.stderr).contains("hidden-test-value"));
            }
            if workload == "short-value-timeout" {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let elapsed = stderr
                    .split_once("error TIMEOUT (wait_timeout): waited ")
                    .and_then(|(_, rest)| rest.split_once(" ms for "))
                    .and_then(|(ms, _)| ms.parse::<u64>().ok());
                assert!(elapsed.is_some_and(|ms| ms >= 1200), "{stderr}");
            }
            samples.push(proof.sample(workload, &output, &trace, attached));
        }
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
