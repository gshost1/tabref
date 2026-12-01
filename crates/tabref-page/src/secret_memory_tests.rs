use super::*;

fn doc<'a>(tab: &'a str, loader: &'a str) -> DocKey<'a> {
    DocKey::new(tab, Some(loader))
}

#[test]
fn a_noted_field_is_remembered_by_tab_document_and_node() {
    note_password_field(doc("memory-tab-a", "L1"), 41);
    assert!(was_password_field(doc("memory-tab-a", "L1"), 41));
    assert!(!was_password_field(doc("memory-tab-b", "L1"), 41));
    assert!(!was_password_field(doc("memory-tab-a", "L1"), 42));
    assert!(!was_password_field(doc("memory-tab-a", "L2"), 41));
}

#[test]
fn an_unknown_document_checks_every_document_of_its_tab_and_notes_nothing() {
    note_password_field(doc("memory-tab-u", "L1"), 7);
    assert!(was_password_field(DocKey::new("memory-tab-u", None), 7));
    assert!(!was_password_field(DocKey::new("memory-tab-u", None), 8));
    note_password_field(DocKey::new("memory-tab-u", Some("")), 9);
    assert!(!was_password_field(DocKey::new("memory-tab-u", None), 9));
}

#[test]
fn a_gone_document_is_forgotten_and_not_merged_back() {
    note_password_field(doc("memory-tab-g", "old"), 2);
    note_password_field(doc("memory-tab-g", "kept"), 3);
    note_password_field(doc("memory-tab-h", "old"), 2);
    forget_gone_documents("memory-tab-g", ["kept", "new"]);
    assert!(!was_password_field(doc("memory-tab-g", "old"), 2));
    assert!(was_password_field(doc("memory-tab-g", "kept"), 3));
    assert!(was_password_field(doc("memory-tab-h", "old"), 2));
    remember_password_fields(&[("memory-tab-g".to_owned(), "old".to_owned(), 2)]);
    assert!(!was_password_field(doc("memory-tab-g", "old"), 2));
    assert!(
        !password_fields()
            .iter()
            .any(|(tab, loader, _)| tab == "memory-tab-g" && loader == "old")
    );
}

#[test]
fn loaded_fields_come_back_in_order_without_repeats() {
    let field = |backend| ("memory-tab-c".to_owned(), "L".to_owned(), backend);
    remember_password_fields(&[field(1), field(2)]);
    remember_password_fields(&[field(1)]);
    let mine: Vec<i64> = password_fields()
        .into_iter()
        .filter(|(tab, _, _)| tab == "memory-tab-c")
        .map(|(_, _, backend)| backend)
        .collect();
    assert_eq!(mine, [1, 2]);
}

#[test]
fn the_oldest_field_is_forgotten_past_the_limit() {
    let mut seen = Seen::default();
    let field = |backend| ("memory-tab-d".to_owned(), "L".to_owned(), backend);
    for backend in 0..=i64::try_from(MAX_REMEMBERED).unwrap() {
        seen.note(field(backend));
    }
    assert!(!seen.known.contains(&field(0)));
    assert!(seen.known.contains(&field(1)));
    assert_eq!(seen.order.len(), MAX_REMEMBERED);
    assert_eq!(seen.known.len(), MAX_REMEMBERED);
}
