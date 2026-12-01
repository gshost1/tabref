use super::*;

pub(super) fn model() -> PageModel {
    PageModel {
        tab: "tab".into(),
        version: 1,
        url: "https://example.test/old".into(),
        title: "old".into(),
        body: block(
            1,
            BlockKind::Generic,
            vec![
                Item::Block(block(3, BlockKind::Paragraph, vec![text(4, "hello")])),
                Item::Control(control(5)),
            ],
        ),
        dialogs: block(2, BlockKind::Dialogs, vec![]),
        ref_order: vec![],
        frames: Frames::default(),
        truncated: None,
    }
}

pub(super) fn block(id: u64, kind: BlockKind, items: Vec<Item>) -> Block {
    Block {
        id: NodeId(id),
        kind,
        items,
        key: None,
        label: None,
        stable: None,
        rows_below: None,
    }
}

pub(super) fn text(id: u64, text: &str) -> Item {
    Item::Text {
        id: NodeId(id),
        text: text.into(),
    }
}

pub(super) fn stable() -> StableKey {
    StableKey {
        key: "sk1:test".into(),
        ambiguous: false,
    }
}

pub(super) fn control(id: u64) -> Control {
    Control {
        id: NodeId(id),
        stable: stable(),
        role: "textfield".into(),
        name: "Search".into(),
        href: None,
        value: Some("previous".into()),
        states: vec!["focused".into(), "editable".into()],
        options: vec![],
        clickable: false,
        addressable: true,
    }
}

pub(super) fn set(records: Vec<Change>) -> ChangeSet {
    ChangeSet {
        from: 1,
        to: 3,
        navigated: false,
        overflow: false,
        coverage: Coverage::default(),
        churn: vec![],
        records,
    }
}

pub(super) fn frames() -> Frames {
    Frames {
        stats: FrameStats {
            unread: 1,
            ..FrameStats::default()
        },
        skipped: vec![SkippedFrame {
            frame_id: "frame".into(),
            url: "https://example.test/frame".into(),
            reason: FrameSkipReason::TimedOut,
            out_of_process: true,
        }],
    }
}

pub(super) fn truncation() -> Truncation {
    Truncation {
        frames: vec![TruncatedFrame {
            frame: "main".into(),
            nodes_left: 13,
        }],
    }
}
