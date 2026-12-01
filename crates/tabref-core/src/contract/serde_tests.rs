use std::fmt::Debug;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;

use super::legacy::{LegacyReport, PageChanges, ReplacedRows, SettleOutcome, TextChange};
use super::test_model::*;
use super::*;

fn round_trip<T: Debug + PartialEq + Serialize + DeserializeOwned>(value: T) {
    let encoded = serde_json::to_vec(&value).unwrap();
    assert_eq!(serde_json::from_slice::<T>(&encoded).unwrap(), value);
}

fn settle() -> Settle {
    Settle {
        ms: 20,
        end: SettleEnd::Quiet,
        near_empty: false,
    }
}

fn request() -> Event {
    Event::Request {
        id: "request".into(),
        method: "GET".into(),
        url: "https://example.test".into(),
        status: Some(200),
        bytes: 1024,
        ms: 12,
    }
}

#[test]
fn legacy_types_and_shared_inputs_round_trip() {
    let words = [Word::bare("button"), Word::quoted("Submit")];
    round_trip(words[0].clone());
    round_trip(Locator::from_words(&words).unwrap());
    round_trip(ScopeKind::After);
    round_trip(BlockKind::Heading(2));
    round_trip(BlockKind::Dialogs);
    round_trip(FrameSkipReason::Unreadable);
    round_trip(frames().stats);
    round_trip(frames().skipped.remove(0));
    round_trip(SelectOption {
        label: "Item".into(),
        value: "value".into(),
        selected: true,
    });
    round_trip(ElementReading {
        value: Some("text".into()),
        text: None,
        checked: Some(false),
    });
    let change = TextChange::Changed {
        before: "before".into(),
        after: "after".into(),
    };
    round_trip(change.clone());
    let rows: ReplacedRows = vec![(1, vec![(123, "row".into())])];
    round_trip(rows.clone());
    let page = PageChanges {
        replaced_rows: rows,
        changes: vec![change],
        ..PageChanges::default()
    };
    let settle = SettleOutcome {
        dialogs: vec![json!({"type": "alert"})],
        ..SettleOutcome::default()
    };
    round_trip(page.clone());
    round_trip(settle.clone());
    round_trip(LegacyReport { page, settle });
}

#[test]
fn model_and_changes_round_trip() {
    let page = model();
    round_trip(page.clone());
    round_trip(page.tab.clone());
    round_trip(page.body.clone());
    round_trip(NodeId(4));
    round_trip(stable());
    round_trip(text(4, "next"));
    round_trip(control(5));
    round_trip(RefNode {
        id: NodeId(5),
        role: "textfield".into(),
        name: None,
    });
    round_trip(frames());
    round_trip(truncation());
    round_trip(truncation().frames.remove(0));
    round_trip(Coverage {
        unread_frames: 1,
        unchecked_blocks: 2,
    });
    let record = Change::BlockMeta {
        id: page.body.id,
        kind: BlockKind::Generic,
        key: None,
        label: None,
        stable: Some(stable()),
    };
    let changes = set(vec![record.clone()]);
    round_trip(record);
    round_trip(changes.clone());
    round_trip(Since::Changes(changes));
    round_trip(Since::Gone);
    let reason = ApplyErrorReason::TextMismatch(NodeId(4));
    round_trip(reason.clone());
    round_trip(ApplyError {
        index: Some(0),
        reason,
    });
}

#[test]
fn actions_round_trip_and_codes_use_closed_wire_strings() {
    round_trip(Target::Id(NodeId(5)));
    round_trip(Target::Locate(Locator {
        name: Some("Submit".into()),
        ..Locator::default()
    }));
    let scroll = ScrollTo::By { dx: 1.5, dy: -8.0 };
    round_trip(scroll.clone());
    round_trip(Action::Scroll(scroll));
    round_trip(Action::Upload {
        files: vec!["example.txt".into()],
    });
    let readback = Readback::Field {
        value: Some("value".into()),
    };
    round_trip(readback.clone());
    let delivery = Delivery::Uncertain {
        code: UncertainCode::CdpTargetGone,
        details: json!({"some": "detail"}),
    };
    round_trip(delivery.clone());
    round_trip(Delivery::Delivered { verified: true });
    round_trip(ActionOutcome {
        target: NodeId(5),
        delivery,
        settle: settle(),
        changes: Since::Gone,
        events: vec![request()],
        readback: Some(readback),
        legacy: None,
    });
    round_trip(Refusal {
        code: RefusalCode::LocateAmbiguous,
        details: json!({}),
        candidates: vec![NodeId(5)],
    });

    for (code, wire) in [
        (RefusalCode::StaleRef, "stale_ref"),
        (RefusalCode::DeadlineBeforeSend, "deadline_before_send"),
        (RefusalCode::LocateNotFound, "locate_not_found"),
        (RefusalCode::CdpOptionAmbiguous, "cdp_option_ambiguous"),
        (
            RefusalCode::CdpConnectionRejected,
            "cdp_connection_rejected",
        ),
        (
            RefusalCode::CdpEndpointUnavailable,
            "cdp_endpoint_unavailable",
        ),
        (RefusalCode::CdpTimeout, "cdp_timeout"),
        (RefusalCode::CdpTransportClosed, "cdp_transport_closed"),
        (RefusalCode::CdpTransportFailed, "cdp_transport_failed"),
    ] {
        round_trip(code);
        assert_eq!(serde_json::to_value(code).unwrap(), wire);
    }
    round_trip(UncertainCode::CdpValueAdjusted);
    assert_eq!(
        serde_json::to_value(UncertainCode::CdpValueAdjusted).unwrap(),
        "cdp_value_adjusted"
    );
    assert!(serde_json::from_value::<RefusalCode>(json!("unknown_code")).is_err());
    assert!(serde_json::from_value::<UncertainCode>(json!("unknown_code")).is_err());
}

#[test]
fn queries_waits_and_events_round_trip() {
    round_trip(Look {
        model: model(),
        since: Some(Since::Gone),
    });
    round_trip(Hit {
        hits: 2,
        section: vec!["main".into()],
        line: "line".into(),
        control: None,
        hidden: true,
        expander: Some(control(5)),
    });
    round_trip(TabInfo {
        id: "tab".into(),
        index: 1,
        url: model().url,
        title: model().title,
    });
    round_trip(OpenOutcome {
        tab: "tab".into(),
        url: model().url,
        title: model().title,
        settle: settle(),
        events: vec![request()],
    });
    let json: Json = json!({"name": 1});
    round_trip(json);
    let png: Png = vec![137, 80, 78, 71];
    round_trip(png);
    let cursor: EventCursor = 41;
    round_trip(cursor);
    round_trip(request());
    round_trip(EventSlice {
        events: vec![request()],
        cursor,
        lost: 1,
    });

    let state = ElementState::Value("value".into());
    round_trip(state.clone());
    round_trip(WaitFor::Element {
        target: Target::Id(NodeId(5)),
        state,
    });
    let observed = StateWait {
        held: true,
        now: "value".into(),
    };
    round_trip(observed.clone());
    round_trip(WaitOutcome::Element(observed));
    for condition in [
        WaitFor::Text("text".into()),
        WaitFor::Gone("gone".into()),
        WaitFor::Url("url".into()),
        WaitFor::Idle,
        WaitFor::Download,
    ] {
        round_trip(condition);
    }
}

#[test]
fn settle_config_defaults_round_trip() {
    let config = EngineConfig::default();
    assert_eq!(
        config,
        EngineConfig {
            settle: SettleConfig {
                network_quiet_ms: 50,
                network_cap_ms: 1500,
                dom_quiet_ms: 30,
                dom_cap_ms: 300,
                hard_cap_ms: 5000,
            },
            record_cap: 2000,
            history_versions: 64,
            event_cap: 1000,
            request_cap: 500,
            node_budget_per_frame: 20000,
        }
    );
    round_trip(config.settle.clone());
    round_trip(config);
    round_trip(settle());
    round_trip(SettleEnd::Deadline);
}
