use super::*;

#[test]
fn a_noted_field_is_remembered_by_tab_and_node() {
    note_password_field("memory-tab-a", 41);
    assert!(was_password_field("memory-tab-a", 41));
    assert!(!was_password_field("memory-tab-b", 41));
    assert!(!was_password_field("memory-tab-a", 42));
}

#[test]
fn loaded_fields_come_back_in_order_without_repeats() {
    remember_password_fields(&[
        ("memory-tab-c".to_owned(), 1),
        ("memory-tab-c".to_owned(), 2),
    ]);
    remember_password_fields(&[("memory-tab-c".to_owned(), 1)]);
    let mine: Vec<i64> = password_fields()
        .into_iter()
        .filter(|(tab, _)| tab == "memory-tab-c")
        .map(|(_, backend)| backend)
        .collect();
    assert_eq!(mine, [1, 2]);
}

#[test]
fn the_oldest_field_is_forgotten_past_the_limit() {
    let mut seen = Seen::default();
    for backend in 0..=i64::try_from(MAX_REMEMBERED).unwrap() {
        seen.note(("memory-tab-d".to_owned(), backend));
    }
    assert!(!seen.known.contains(&("memory-tab-d".to_owned(), 0)));
    assert!(seen.known.contains(&("memory-tab-d".to_owned(), 1)));
    assert_eq!(seen.order.len(), MAX_REMEMBERED);
    assert_eq!(seen.known.len(), MAX_REMEMBERED);
}
