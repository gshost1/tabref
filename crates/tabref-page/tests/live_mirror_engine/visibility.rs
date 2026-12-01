use super::*;

fn assert_css_visibility(html: &str, hide: &str, show: &str) {
    let visible = |model: &PageModel| assert!(text(&model.body).contains("Visibility probe"));
    let hidden = |model: &PageModel| assert!(!text(&model.body).contains("Visibility probe"));
    check(html, &[("", &visible), (hide, &hidden), (show, &visible)]);
}

#[test]
fn css_sibling_combinator() {
    assert_css_visibility(
        "<style>.t.open + .panel {display:none}</style><div class=t></div><p class=panel>Visibility probe</p>",
        "document.querySelector('.t').classList.add('open')",
        "document.querySelector('.t').classList.remove('open')",
    );
}

#[test]
fn css_data_attribute() {
    assert_css_visibility(
        "<style>[data-state=closed] .c {display:none}</style><div data-state=open><p class=c>Visibility probe</p></div>",
        "document.querySelector('[data-state]').dataset.state='closed'",
        "document.querySelector('[data-state]').dataset.state='open'",
    );
}

#[test]
fn css_has_checked() {
    assert_css_visibility(
        "<style>div:has(input:checked) p {display:none}</style><div><input type=checkbox><p>Visibility probe</p></div>",
        "document.querySelector('input').checked=true",
        "document.querySelector('input').checked=false",
    );
}

#[test]
fn css_aria_expanded_sibling() {
    assert_css_visibility(
        "<style>[aria-expanded=false] + ul {display:none}</style><p aria-expanded=true>Toggle</p><ul><li>Visibility probe</li></ul>",
        "document.querySelector('[aria-expanded]').setAttribute('aria-expanded','false')",
        "document.querySelector('[aria-expanded]').setAttribute('aria-expanded','true')",
    );
}

#[test]
fn cssom_insert_and_delete_rule() {
    assert_css_visibility(
        "<style></style><p class=probe>Visibility probe</p>",
        "document.styleSheets[0].insertRule('.probe {display:none}')",
        "document.styleSheets[0].deleteRule(0)",
    );
}

#[test]
fn css_change_outside_rotation_reports_unchecked_coverage() {
    let Some(path) = std::env::var_os("TABREF_MIRROR_VERIFY") else {
        return;
    };
    if !live() {
        return;
    }
    let html = format!(
        "<style></style>{}<p id=probe>Outside rotation</p>",
        "<div></div>".repeat(19_995)
    );
    let port = serve(&[("/", &html)]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(
        connect_to(&chrome),
        EngineConfig {
            node_budget_per_frame: 20_010,
            ..EngineConfig::default()
        },
    );
    let tab = &page.target_id;
    let limit = || tabref_core::Deadline::after(60_000).unwrap();
    let first = engine.look(tab, None, None, limit()).unwrap();
    assert!(text(&first.model.body).contains("Outside rotation"));
    eval(
        &mut command,
        &page.session_id,
        "document.styleSheets[0].insertRule('#probe {display:none}')",
    );
    let after = engine
        .look(tab, None, Some(first.model.version), limit())
        .unwrap();
    assert!(
        text(&after.model.body).contains("Outside rotation"),
        "the probe must be outside this flush's rotation"
    );
    let Some(tabref_core::contract::Since::Changes(changes)) = after.since else {
        panic!("retained version must produce a ChangeSet");
    };
    assert_eq!(changes.coverage.unchecked_elements, 14_000);
    let line = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|line| line["tab"] == *tab)
        .unwrap();
    assert_eq!(line["unchecked"], 14_000);
    assert_eq!(line["shadow_gaps"], 0);
    engine.shutdown(limit());
}

#[test]
fn quiet_visibility_rotation_converges_without_new_versions() {
    use tabref_core::contract::Since;
    if !live() {
        return;
    }
    let html = format!("<style></style>{}", "<div></div>".repeat(19_996));
    let port = serve(&[("/", &html)]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(
        connect_to(&chrome),
        EngineConfig {
            node_budget_per_frame: 20_010,
            ..EngineConfig::default()
        },
    );
    let tab = &page.target_id;
    let limit = || tabref_core::Deadline::after(60_000).unwrap();
    let version = engine.look(tab, None, None, limit()).unwrap().model.version;
    let mut counts = Vec::new();
    for _ in 0..4 {
        let look = engine.look(tab, None, Some(version), limit()).unwrap();
        assert_eq!(look.model.version, version);
        let Some(Since::Changes(changes)) = look.since else {
            panic!("expected changes");
        };
        counts.push(changes.coverage.unchecked_elements);
    }
    assert_eq!(counts, [14_000, 8_000, 2_000, 0]);
    eval(
        &mut command,
        &page.session_id,
        "document.styleSheets[0].insertRule('div {color:red}')",
    );
    let look = engine.look(tab, None, Some(version), limit()).unwrap();
    assert_eq!(look.model.version, version);
    let Some(Since::Changes(changes)) = look.since else {
        panic!("expected changes");
    };
    assert_eq!(changes.coverage.unchecked_elements, 14_000);
    eprintln!("quiet 20k rotation: {counts:?}, version bumps: 0; CSSOM reset: 14000");
    engine.shutdown(limit());
}
