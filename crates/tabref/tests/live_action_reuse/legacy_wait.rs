use super::*;

#[test]
fn adopted_present_ref_wait_keeps_the_direct_trace() {
    if !live() {
        return;
    }
    let tabref = harness("legacy-wait-trace");
    let proxy = Proxy::new(&tabref.browser);
    let paths = scratch("legacy-wait-trace");
    let port = serve(&[("/wait", "<label>Field <input value=ready></label>")]);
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
    let batch = format!("expect {short} is value=ready\n");
    let mut proof = Proof::new("wait", warm, &paths.0, port);
    proof.replace(snapshot.clone(), "<snapshot>");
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
            call(binary, store.base_dir(), &proxy, &["js", "true"], ""),
            &["js"],
        );
        let mut samples = Vec::new();
        for &(workload, args, stdin, succeeds) in workloads {
            let (output, trace, attached) =
                measure(binary, store.base_dir(), &proxy, (args, stdin), warm);
            assert_eq!(output.status.success(), succeeds, "{args:?}: {output:?}");
            assert!(
                trace
                    .iter()
                    .any(|method| method == "Runtime.callFunctionOn"),
                "{args:?}: {output:?}; {trace:?}"
            );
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
