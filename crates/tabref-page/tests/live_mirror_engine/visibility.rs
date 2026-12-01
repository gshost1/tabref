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
