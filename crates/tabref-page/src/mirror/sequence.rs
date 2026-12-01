use super::wire::{Message, MessageHeader, MirrorEventKind, Resync};

#[derive(Debug, Default)]
pub(super) struct Sequence {
    last: Option<(String, u64)>,
}

impl Sequence {
    pub(super) fn document(&self) -> Option<&str> {
        self.last.as_ref().map(|(doc, _)| doc.as_str())
    }

    pub(super) fn accept(&mut self, message: Message) -> MirrorEventKind {
        let (doc, seq, version) = match &message {
            Message::Hello(msg) => (&msg.doc, msg.seq, Some(msg.v)),
            Message::Batch(msg) => (&msg.doc, msg.seq, Some(msg.v)),
            Message::Resync(msg) => (&msg.doc, msg.seq, None),
        };
        let expected = match (&self.last, &message) {
            (_, Message::Hello(_)) => Some(0),
            (Some((previous_doc, last)), _) if previous_doc == doc => last.checked_add(1),
            _ => None,
        };
        let problem = if version.is_some_and(|v| v != 1) {
            Some("wire_version")
        } else if expected != Some(seq) && !matches!(message, Message::Resync(_)) {
            Some("seq_gap")
        } else {
            None
        };
        if !matches!(&self.last, Some((previous_doc, last)) if previous_doc == doc && *last > seq) {
            self.last = Some((doc.clone(), seq));
        }
        if let Some(reason) = problem {
            return MirrorEventKind::Resync(Resync {
                doc: doc.clone(),
                seq,
                reason: reason.to_owned(),
            });
        }
        match message {
            Message::Hello(hello) => MirrorEventKind::Hello(hello),
            Message::Batch(batch) => MirrorEventKind::Batch(batch),
            Message::Resync(resync) => MirrorEventKind::Resync(resync),
        }
    }

    pub(super) fn binding_overflow(&self) -> Resync {
        self.resync("binding_overflow")
    }

    pub(super) fn malformed(&mut self, raw: &str) -> Resync {
        if let Ok(MessageHeader { doc, seq }) = serde_json::from_str(raw) {
            if !matches!(&self.last, Some((old_doc, last)) if *old_doc == doc && *last > seq) {
                self.last = Some((doc, seq));
            }
        } else if let Some((_, seq)) = &mut self.last {
            *seq = seq.saturating_add(1);
        }
        self.resync("malformed_binding_payload")
    }

    pub(super) fn resync(&self, reason: &str) -> Resync {
        let (doc, seq) = self.last.clone().unwrap_or_default();
        Resync {
            doc,
            seq,
            reason: reason.to_owned(),
        }
    }
}
