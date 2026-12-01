use super::*;

const PAGE: &str = r#"<div style="height:100px;overflow:auto">
<div style="height:400px"></div><button>Anchor</button>
<button aria-label="Flat" style="display:contents"></button><div style="height:8000px"></div>
</div>"#;

#[test]
fn adopted_bound_scrolls_keep_the_direct_trace() {
    if !live() {
        return;
    }
    let tabref = harness("legacy-scroll");
    let proxy = Proxy::new(&tabref.browser);
    let paths = scratch("legacy-scroll");
    let port = serve(&[("/scroll", PAGE)]);
    let url = format!("http://127.0.0.1:{port}/scroll");
    let candidate = OsStr::new(env!("CARGO_BIN_EXE_tabref"));
    let direct = std::env::var_os("TABREF_DIRECT_02");
    let warm = usize::from(std::env::var_os("TABREF_NO_DAEMON").is_none_or(|v| v.is_empty()));
    let mut proof = Proof::new("scroll", warm, &paths.0, port);
    let mut direct_samples = None;
    for (binary, name) in direct
        .as_deref()
        .into_iter()
        .map(|b| (b, "direct"))
        .chain(candidate_run(candidate))
    {
        let home = paths.0.join(name);
        checked(call(binary, &home, &proxy, &["open", &url], ""), &["open"]);
        checked(call(binary, &home, &proxy, &["snap"], ""), &["snap"]);
        let store = RefStore::new(home.clone());
        let snapshot = store.latest_id().unwrap();
        let map = store.load(&snapshot).unwrap();
        let element = |name| {
            map.refs
                .iter()
                .position(|entry| entry.name.as_deref() == Some(name))
                .unwrap()
                + 1
        };
        let anchor = format!("e{}", element("Anchor"));
        let full = format!("@{snapshot}:{anchor}");
        let flat = format!("@e{}", element("Flat"));
        let flat_token = ElementToken::parse(&map.refs[element("Flat") - 1].token).unwrap();
        let rendered_error = format!(
            "DOM node {} has no rendered box",
            flat_token.backend_node_id
        );
        proof.replace(rendered_error, "DOM node <node> has no rendered box");
        let batch = format!("scroll {anchor}\n");
        let workloads: &[(&str, &[&str], &str, bool)] = &[
            ("into", &["scroll", &anchor], "", true),
            ("in-element", &["scroll", "down", &full], "", true),
            ("batch-into", &["do"], &batch, true),
            ("not-rendered", &["scroll", &flat], "", false),
        ];
        let mut samples = Vec::new();
        for &(workload, args, stdin, succeeds) in workloads {
            let (output, trace, attached) = measure(binary, &home, &proxy, (args, stdin), warm);
            assert_eq!(output.status.success(), succeeds, "{args:?}: {output:?}");
            samples.push(proof.sample(workload, &output, &trace, attached));
        }
        if let Some(expected) = &direct_samples {
            assert_eq!(expected, &samples);
        }
        proof.check(name == "direct", &samples);
        if name == "direct" {
            direct_samples = Some(samples);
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
