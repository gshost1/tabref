use tabref_core::RefStore;

use super::{STATE_FILE, load, save};

fn store(name: &str) -> RefStore {
    let dir = std::env::temp_dir().join(format!(
        "tabref-password-memory-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    RefStore::new(dir)
}

#[test]
fn saved_fields_load_back_in_another_command() {
    let first = store("first");
    tabref_page::remember_password_fields(&[("memory-save-tab".to_owned(), "L".to_owned(), 77)]);
    save(&first, None);
    let text = first.read_state(STATE_FILE).unwrap();
    assert!(text.contains("[\"memory-save-tab\",\"L\",77]"), "{text}");
    let second = store("second");
    second
        .write_state(STATE_FILE, r#"[["memory-load-tab","L2",5]]"#)
        .unwrap();
    let _ = load(&second);
    assert!(tabref_page::password_fields().contains(&(
        "memory-load-tab".to_owned(),
        "L2".to_owned(),
        5
    )));
}

#[test]
fn a_broken_state_file_is_ignored() {
    let broken = store("broken");
    broken.write_state(STATE_FILE, "not json").unwrap();
    let original = load(&broken);
    tabref_page::remember_password_fields(&[("memory-broken-tab".to_owned(), "L".to_owned(), 3)]);
    save(&broken, original.as_deref());
    assert_ne!(broken.read_state(STATE_FILE).as_deref(), Some("not json"));
}
