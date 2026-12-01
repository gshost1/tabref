use tabref_page::escape_line;

use super::super::tokens::quote;

pub(crate) fn notes_line(notes: &[String]) -> Option<String> {
    (!notes.is_empty()).then(|| {
        let text = notes
            .iter()
            .map(|note| escape_line(note, false))
            .collect::<Vec<_>>();
        format!("notes: {}", text.join(" · "))
    })
}

pub(crate) fn note_receipt(count: usize, dropped: Option<&str>) -> String {
    let receipt = format!("ok note ({count} of 5)");
    match dropped {
        Some(text) => format!("{receipt}; dropped {}", quote(text)),
        None => receipt,
    }
}
