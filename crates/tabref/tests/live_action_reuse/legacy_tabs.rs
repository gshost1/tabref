use super::*;

#[test]
fn tabs_keep_the_direct_saved_order_and_trace() {
    if !live() {
        return;
    }
    let harness = harness("legacy-tabs-trace");
    let proxy = Proxy::new(&harness.browser);
    let paths = scratch("legacy-tabs-trace");
    let port = serve(&[
        ("/one", "<title>One</title>"),
        ("/two", "<title>Two</title>"),
    ]);
    let one = format!("http://127.0.0.1:{port}/one");
    let two = format!("http://127.0.0.1:{port}/two");
    let candidate = OsStr::new(env!("CARGO_BIN_EXE_tabref"));
    let direct = std::env::var_os("TABREF_DIRECT_02");
    let seed = RefStore::new(paths.0.join("seed"));
    let warm = std::env::var_os("TABREF_NO_DAEMON").is_none_or(|v| v.is_empty());
    for args in [&["open", &one][..], &["open", "--new-tab", &two]] {
        checked(call(candidate, seed.base_dir(), &proxy, args, ""), args);
    }
    let order_key = format!(
        "tab-order-{}",
        proxy
            .endpoint
            .split('/')
            .nth(2)
            .unwrap()
            .split(':')
            .next_back()
            .unwrap()
    );
    checked(
        call(candidate, seed.base_dir(), &proxy, &["tabs"], ""),
        &["tabs"],
    );
    let saved = seed.read_state(&order_key).unwrap();
    let ids: Vec<_> = saved.lines().collect();
    let [first, second] = ids.as_slice() else {
        panic!("expected two tabs: {ids:?}");
    };
    let mut proof = Proof::new("tabs", usize::from(warm), &paths.0, port);
    for (id, long, short) in [(first, "<one-id>", "<one>"), (second, "<two-id>", "<two>")] {
        proof.replace((*id).to_owned(), long);
        proof.replace(id[..8].to_owned(), short);
    }
    if warm {
        checked(
            call(candidate, seed.base_dir(), &proxy, &["daemon", "stop"], ""),
            &["daemon", "stop"],
        );
    }
    let state = format!("{second}\n{first}");
    for (binary, name) in direct
        .as_deref()
        .into_iter()
        .map(|b| (b, "direct"))
        .chain(candidate_run(candidate))
    {
        let store = RefStore::new(paths.0.join(name));
        store.write_state(&order_key, &state).unwrap();
        let command = ["--tab", "1", "tabs"];
        let mut samples = Vec::new();
        for (workload, args) in [
            ("saved-order", &command[..]),
            ("saved-order-json", &["--tab", "1", "--json", "tabs"]),
        ] {
            count(&proxy, 0);
            let mark = proxy.mark();
            let output = checked(call(binary, store.base_dir(), &proxy, args, ""), args);
            count(&proxy, 0);
            let trace = proxy.since(mark);
            assert!(
                !trace.iter().any(|m| matches!(
                    m.as_str(),
                    "Target.attachToTarget" | "Target.detachFromTarget"
                )),
                "{trace:?}"
            );
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("One"),
                "{output:?}"
            );
            samples.push(proof.sample(workload, &output, &trace, [0, 0]));
            assert_eq!(
                store.read_state(&order_key).as_deref(),
                Some(state.as_str())
            );
        }
        proof.check(name == "direct", &samples);
        if warm {
            checked(
                call(binary, store.base_dir(), &proxy, &["daemon", "stop"], ""),
                &["daemon", "stop"],
            );
        }
    }
}
