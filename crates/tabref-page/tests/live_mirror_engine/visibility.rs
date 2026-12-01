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
fn web_animation_with_fill_updates_visibility() {
    assert_css_visibility(
        "<p>Visibility probe</p>",
        "document.querySelector('p').animate({visibility:['visible','hidden']},{fill:'forwards'}).finish()",
        "document.getAnimations().forEach(animation => animation.cancel())",
    );
}

#[test]
fn custom_element_definition_without_a_shadow_reveals_content() {
    check(
        "<style>x-probe:not(:defined){display:none}</style><x-probe>Definition probe</x-probe>",
        &[
            ("true", &|model| {
                assert!(!text(&model.body).contains("Definition probe"))
            }),
            (
                "customElements.define('x-probe', class extends HTMLElement {})",
                &|model| assert!(text(&model.body).contains("Definition probe")),
            ),
        ],
    );
}

#[test]
fn cached_look_invalidates_for_scripted_value_focus_checked_and_history() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<style>main:has(input:checked) p{display:none}</style><main><input aria-label=Message id=message><input type=checkbox id=box><p>Visibility probe</p></main>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut read = |script| {
        eval(&mut command, &page.session_id, script);
        engine
            .look_shared(&page.target_id, None, None, deadline())
            .unwrap()
            .model
    };
    let first = read("true");
    assert!(std::sync::Arc::ptr_eq(&first, &read("true")));
    let changed = read("message.value = 'updated'");
    assert_eq!(
        control(&changed.body).unwrap().value.as_deref(),
        Some("updated")
    );
    let focused = read("message.focus()");
    assert!(
        control(&focused.body)
            .unwrap()
            .states
            .iter()
            .any(|state| state == "focused")
    );
    let checked = read("box.checked = true");
    assert!(!text(&checked.body).contains("Visibility probe"));
    let navigated = read("history.pushState(null, '', '/history-probe')");
    assert!(navigated.url.ends_with("/history-probe"));
    assert!(std::sync::Arc::ptr_eq(&navigated, &read("true")));
    engine.shutdown(deadline());
}

#[test]
fn scripted_scroll_inside_shadow_root_refreshes_rows_below() {
    fn rows(block: &Block) -> Option<u32> {
        block.rows_below.or_else(|| {
            block.items.iter().find_map(|item| match item {
                Item::Block(child) => rows(child),
                _ => None,
            })
        })
    }
    check(
        "<div id=host></div><script>host.attachShadow({mode:'open'}).innerHTML='<style>ul{height:40px;overflow:auto;margin:0;padding:0}li{height:20px}</style><ul><li>A</li><li>B</li><li>C</li><li>D</li></ul>'</script>",
        &[
            ("true", &|model| assert_eq!(rows(&model.body), Some(2))),
            (
                "host.shadowRoot.querySelector('ul').scrollTop = 20",
                &|model| assert_eq!(rows(&model.body), Some(1)),
            ),
        ],
    );
}

#[test]
fn fallback_group_name_skips_control_contents_and_hidden_text() {
    fn group(block: &Block) -> Option<&str> {
        block.items.iter().find_map(|item| match item {
            Item::Control(control) if control.role == "group" => Some(control.name.as_str()),
            Item::Block(child) => group(child),
            _ => None,
        })
    }
    check(
        "<div style='position:relative'><label for='cat'>Category<textarea>Default textarea value</textarea><select><option>Option text</option></select><script>/* script text */</script><style>/* style text */</style><span hidden>Hidden span</span><span style='display:none'>CSS-hidden span</span></label><input id='cat' role='combobox' aria-expanded='false'></div>",
        &[("true", &|model| {
            assert_eq!(group(&model.body), Some("Category"))
        })],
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
