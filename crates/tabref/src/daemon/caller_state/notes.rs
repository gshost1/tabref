pub(crate) const NOTE_LIMIT: usize = 5;
pub(crate) const NOTE_LENGTH: usize = 80;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum NoteStep {
    Pin(String),
    Clear,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NoteReceipt {
    pub(crate) count: usize,
    pub(crate) dropped: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct NoteTooLong;

impl NoteStep {
    pub(crate) fn apply(self, notes: &mut Vec<String>) -> Result<NoteReceipt, NoteTooLong> {
        let dropped = match self {
            Self::Pin(text) => {
                if text.chars().count() > NOTE_LENGTH {
                    return Err(NoteTooLong);
                }
                let dropped = (notes.len() >= NOTE_LIMIT).then(|| {
                    let oldest = notes.remove(0);
                    notes.drain(..notes.len().saturating_sub(NOTE_LIMIT - 1));
                    oldest
                });
                notes.push(text);
                dropped
            }
            Self::Clear => {
                notes.clear();
                None
            }
        };
        Ok(NoteReceipt {
            count: notes.len(),
            dropped,
        })
    }
}
