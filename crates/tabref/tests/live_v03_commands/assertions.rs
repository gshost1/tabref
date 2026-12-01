pub(super) fn assert_delta_or_view(reply: &serde_json::Value) -> bool {
    let mut lines = reply["text"].as_str().unwrap().lines();
    assert!(lines.next().unwrap().starts_with("error "), "{reply}");
    let effect = lines
        .find(|line| !line.starts_with("hint: ") && !line.starts_with("notes: "))
        .unwrap_or_default();
    if matches!(
        effect,
        "page changed: full view" | "first look: full view" | "too many changes: full view"
    ) {
        assert!(
            lines.next().is_some_and(|line| line.starts_with("page ")),
            "{reply}"
        );
        return true;
    }
    assert!(
        effect == "no visible page change"
            || effect.starts_with("no visible page change; not checked: ")
            || ["+ ", "- ", "~ ", "opened ", "closed "]
                .iter()
                .any(|prefix| effect.starts_with(prefix)),
        "{reply}"
    );
    false
}
