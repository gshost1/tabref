use super::*;

#[test]
fn title_delta_uses_untitled_for_empty_and_url_fallback_titles() {
    let mut look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a8-reorder.json"
    )));
    let url = "https://fixture.test/e.html?token=se%20cret%E2%9C%93&x=a%2Fb";
    look.model.url = url.into();
    let Some(Since::Changes(changes)) = &mut look.since else {
        panic!("the reorder fixture requires changes");
    };
    let fallback = "fixture.test/e.html?token=se cret✓&x=a%2Fb";
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let mut changes = changes.clone();
    for (old, new, expected) in [
        ("fixture.test", fallback, "~ title (untitled) -> (untitled)"),
        ("", "Cart", "~ title (untitled) -> \"Cart\""),
    ] {
        changes.records = vec![
            Change::Title {
                old: old.into(),
                new: new.into(),
            },
            Change::Url {
                old: "https://fixture.test/".into(),
                new: url.into(),
            },
        ];
        let since = Since::Changes(changes.clone());
        let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
        let update = render_delta(
            Delta {
                look: &look,
                since: Some(&since),
                before: None,
                cursor: Some(&cursor),
                receipt_target: None,
            },
            &mut refs,
        );
        assert!(
            update.lines.iter().any(|line| line == expected),
            "{:?}",
            update.lines
        );
    }
}
