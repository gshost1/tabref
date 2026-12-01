use super::*;

const PAGE: &str = r#"<label>Field <input value=stored></label>
<label>Choice <select><option>First</option><option>Second</option></select></label>
<label>Flag <input type=checkbox></label>
<button>Button</button>
<button onclick="history.pushState(null, '', '#moved')">Navigate</button>
<button onclick="window.open('about:blank')">Popup</button>
<label>Popup field <input oninput="window.open('about:blank')"></label>"#;

#[test]
fn ref_actions_keep_the_direct_trace() {
    if !live() {
        return;
    }
    let tabref = harness("legacy-actions");
    let proxy = Proxy::new(&tabref.browser);
    let paths = scratch("legacy-actions");
    let port = serve(&[("/actions", PAGE)]);
    let url = format!("http://127.0.0.1:{port}/actions");
    let candidate = OsStr::new(env!("CARGO_BIN_EXE_tabref"));
    let direct = std::env::var_os("TABREF_DIRECT_02");
    let warm = usize::from(std::env::var_os("TABREF_NO_DAEMON").is_none_or(|v| v.is_empty()));
    let mut proof = Proof::new("actions", warm, &paths.0, port);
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
        let reference = |name, style| {
            let index = map
                .refs
                .iter()
                .position(|entry| entry.name.as_deref() == Some(name))
                .unwrap()
                + 1;
            match style {
                0 => format!("e{index}"),
                1 => format!("@e{index}"),
                _ => format!("@{snapshot}:e{index}"),
            }
        };
        let button = reference("Button", 0);
        let button_at = reference("Button", 1);
        let button_full = reference("Button", 2);
        let field = reference("Field", 0);
        let field_at = reference("Field", 1);
        let field_full = reference("Field", 2);
        let choice = reference("Choice", 0);
        let flag = reference("Flag", 1);
        let navigate = reference("Navigate", 0);
        proof.replace(snapshot.clone(), "<snapshot>");
        let batch = format!("click {button_at}\njs true\n");
        let workloads: &[(&str, &[&str], &str)] = &[
            ("click", &["click", &button], ""),
            ("double-click", &["double-click", &button_at], ""),
            ("hover", &["hover", &button_full], ""),
            ("press", &["press", "Enter", &field], ""),
            ("type", &["type", &field_at, "more"], ""),
            ("fill", &["fill", &field_full, "new"], ""),
            ("select", &["select", &choice, "Second"], ""),
            ("check", &["check", &flag], ""),
            ("already-checked", &["check", &flag], ""),
            ("focus", &["focus", &field_full], ""),
            ("batch", &["do"], &batch),
            ("same-document-click", &["click", &navigate], ""),
        ];
        let mut samples = Vec::new();
        for &(workload, args, stdin) in workloads {
            let (output, trace, attached) = measure(binary, &home, &proxy, (args, stdin), warm);
            samples.push(proof.sample(workload, &checked(output, args), &trace, attached));
        }
        for (workload, action, target) in [
            ("popup-click", "click", reference("Popup", 0)),
            ("popup-fill", "fill", reference("Popup field", 2)),
        ] {
            let mut args = vec![action, target.as_str()];
            if action == "fill" {
                args.push("new");
            }
            count(&proxy, warm);
            let mark = proxy.mark();
            let output = checked(call(binary, &home, &proxy, &args, ""), &args);
            count(&proxy, warm * 2);
            let trace = proxy.since(mark);
            let attach_count = trace
                .iter()
                .filter(|method| *method == "Target.attachToTarget")
                .count();
            assert_eq!(attach_count, 2 - warm, "{workload}: {trace:?}");
            assert!(
                String::from_utf8_lossy(&output.stdout)
                    .contains("opened a new tab, now the current tab")
            );
            samples.push(proof.sample(workload, &output, &trace, [warm, proxy.attached()]));
            checked(call(binary, &home, &proxy, &["close"], ""), &["close"]);
            count(&proxy, warm);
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
