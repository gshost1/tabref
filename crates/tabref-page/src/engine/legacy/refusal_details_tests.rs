use serde_json::{Value, json};
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{
    ActOptions, Action, BlockKind, Engine, EngineConfig, Locator, NodeId, Refusal, RefusalCode,
    ScopeKind, Target,
};
use tabref_core::{AppError, ErrorCode};

use super::{
    ActionDetails, BlockDetails, ControlDetails, set_block_candidates, set_intercepting_control,
};
use crate::act::act_fixture::{deadline, token};
use crate::engine::legacy::{LegacyEngine, control_id};
use crate::engine::shared::refusals;
use crate::locate::locate_errors;
use crate::tree::snapshot_fixture::{main_frame_only, role, session, text};
use crate::{Blocker, CdpConnection, LocateIntent, Unactionable};

const CLICK: Action = Action::Click { count: 1 };

fn assert_refusal(
    refusal: Refusal,
    code: RefusalCode,
    details: Value,
    candidates: &[NodeId],
    legacy: AppError,
) {
    assert_eq!(refusal.code, code);
    assert_eq!(refusal.details, details);
    assert_eq!(refusal.candidates, candidates);
    assert_eq!(
        serde_json::to_string(&refusal.legacy.unwrap()).unwrap(),
        serde_json::to_string(&legacy).unwrap()
    );
}

fn locate_refusal(locator: &Locator, names: [&str; 2]) -> Refusal {
    let transport = || {
        ScriptedTransport::new()
        .expect("Target.setAutoAttach", json!({}))
        .expect("Page.getFrameTree", main_frame_only())
        .expect("DOMSnapshot.captureSnapshot", json!({}))
        .expect(
            "Accessibility.getFullAXTree",
            json!({"nodes":[
                {"nodeId":"1","backendDOMNodeId":1,"role":role("RootWebArea"),"childIds":["2","3"]},
                {"nodeId":"2","backendDOMNodeId":20,"role":role("button"),"name":text(names[0])},
                {"nodeId":"3","backendDOMNodeId":30,"role":role("button"),"name":text(names[1])}
            ]}),
        )
        .expect("Target.setAutoAttach", json!({}))
    };
    let run = |resolve_only| {
        let transport = transport();
        let sent = transport.sent_log();
        let mut connection = CdpConnection::new(transport.boxed());
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = session().target_id;
        engine.adopt_session(&tab, session());
        let target = Target::Locate(locator.clone());
        let refusal = if resolve_only {
            engine
                .resolve(&tab, &target, Some(&CLICK), deadline())
                .unwrap_err()
        } else {
            engine
                .act(&tab, target, CLICK, ActOptions::default(), deadline())
                .unwrap_err()
        };
        assert_eq!(sent.lock().unwrap().len(), 5, "no extra CDP calls");
        refusal
    };
    let refusal = run(false);
    assert_eq!(run(true), refusal);
    refusal
}

fn fixture_id(backend: i64) -> NodeId {
    let mut token = token(backend);
    token.frame_id = "MAIN".into();
    token.loader_id = "LM".into();
    control_id(&token)
}

fn button(name: &str) -> Locator {
    Locator {
        role: Some("button".into()),
        name: Some(name.into()),
        ..Locator::default()
    }
}

#[test]
fn locate_not_found_reports_ranked_closest_controls() {
    let locator = button("Saves");
    let id = fixture_id(20);
    let labels = ["button \"Save\"".to_owned()];
    assert_refusal(
        locate_refusal(&locator, ["Save", "Delete"]),
        RefusalCode::LocateNotFound,
        json!({
            "kind":"locate_not_found", "closest":labels, "query":"button \"Saves\"",
            "query_parts":{"role":"button","name":"Saves","nth":null,"scope":null},
            "count":0, "candidates":[{"id":id,"role":"button","name":"Save","states":[]}]
        }),
        &[id],
        locate_errors::not_found(&locator, LocateIntent::Click, &labels),
    );
}

#[test]
fn locate_ambiguous_distinguishes_identical_labels_by_control_id() {
    let locator = button("Edit");
    let (first, second) = (fixture_id(20), fixture_id(30));
    let labels = ["button \"Edit\"".to_owned(), "button \"Edit\"".to_owned()];
    assert_refusal(
        locate_refusal(&locator, ["Edit", "Edit"]),
        RefusalCode::LocateAmbiguous,
        json!({
            "kind":"locate_ambiguous","matches":labels,"count":2,"query":"button \"Edit\"",
            "query_parts":{"role":"button","name":"Edit","nth":null,"scope":null},
            "candidates":[
                {"id":first,"role":"button","name":"Edit","states":[]},
                {"id":second,"role":"button","name":"Edit","states":[]}
            ]
        }),
        &[first, second],
        locate_errors::ambiguous(&locator, &labels, 2),
    );
}

#[test]
fn locate_nth_out_of_range_keeps_nth_separate_from_query_text() {
    let locator = Locator {
        nth: Some(5),
        ..button("Edit")
    };
    assert_refusal(
        locate_refusal(&locator, ["Edit", "Edit"]),
        RefusalCode::LocateNthOutOfRange,
        json!({
            "kind":"locate_nth_out_of_range","query":"button \"Edit\"","nth":5,"count":2,
            "matches":2,"query_parts":{"role":"button","name":"Edit","nth":5,"scope":null}
        }),
        &[],
        locate_errors::past_last(&locator, 2),
    );
}

#[test]
fn locate_scope_not_found_supplies_text_and_structured_scope() {
    let locator = Locator {
        scope: Some("Order 4411".into()),
        scope_kind: ScopeKind::After,
        ..button("Edit")
    };
    assert_refusal(
        locate_refusal(&locator, ["Edit", "Edit"]),
        RefusalCode::LocateScopeNotFound,
        json!({
            "kind":"locate_scope_not_found","query":"button \"Edit\" after \"Order 4411\"",
            "scope":"Order 4411","query_parts":{
                "role":"button","name":"Edit","nth":null,"scope":{"kind":"after","text":"Order 4411"}
            }
        }),
        &[],
        locate_errors::no_scope("Order 4411"),
    );
}

#[test]
fn target_kind_names_verb_and_rejected_target_kind() {
    let target = Target::Block("Files".into());
    let legacy = refusals::target_kind();
    assert_refusal(
        ActionDetails::new(&target, &CLICK).enrich(refusals::refusal(legacy.clone())),
        RefusalCode::TargetKind,
        json!({"kind":"target_kind","verb":"click","target_kind":"a block","label":"Files"}),
        &[],
        legacy,
    );
}

#[test]
fn block_not_found_has_block_discriminator() {
    let legacy = AppError::new(
        ErrorCode::ElementNotFound,
        "No scrollable block matches \"Files\"",
    )
    .with_details(json!({"kind":"locate_not_found","label":"Files"}));
    assert_refusal(
        ActionDetails::new(&Target::Block("Files".into()), &CLICK)
            .enrich(refusals::refusal(legacy.clone())),
        RefusalCode::LocateNotFound,
        json!({"kind":"block","label":"Files","query":"Files","count":0,"candidates":[]}),
        &[],
        legacy,
    );
}

#[test]
fn block_ambiguous_carries_the_block_kinds_and_ids() {
    let legacy = AppError::new(
        ErrorCode::AmbiguousTarget,
        "Several scrollable blocks match \"Files\"",
    )
    .with_details(json!({"kind":"locate_ambiguous","label":"Files","count":2}));
    let mut refusal = refusals::refusal(legacy.clone());
    set_block_candidates(
        &mut refusal,
        &[
            BlockDetails {
                id: NodeId(21),
                kind: BlockKind::List,
                label: "Files".into(),
            },
            BlockDetails {
                id: NodeId(26),
                kind: BlockKind::Table,
                label: "Files".into(),
            },
        ],
    );
    assert_refusal(
        ActionDetails::new(&Target::Block("Files".into()), &CLICK).enrich(refusal),
        RefusalCode::LocateAmbiguous,
        json!({
            "kind":"block","label":"Files","query":"Files","count":2,
            "candidates":[{"id":21,"kind":"list","label":"Files"},{"id":26,"kind":"table","label":"Files"}]
        }),
        &[NodeId(21), NodeId(26)],
        legacy,
    );
}

fn target_refusal(legacy: &AppError, action: &Action) -> Refusal {
    let mut details = ActionDetails::new(&Target::Id(NodeId(5)), action);
    details.resolution.control = Some(ControlDetails::new(NodeId(5), "button", Some("Save")));
    details.enrich(refusals::refusal(legacy.clone()))
}

macro_rules! blocker_tests {
    ($($test:ident: $blocker:ident => ($code:ident, $kind:literal, $states:tt)),+ $(,)?) => {$(
        #[test]
        fn $test() {
            let error = Unactionable { blocker: Blocker::$blocker, detail: "reason".into(), waited_ms: 25 }
                .error("{subject}");
            assert_refusal(
                target_refusal(&error, &CLICK),
                RefusalCode::$code,
                json!({
                    "kind":$kind,"reason":"reason","waited_ms":25,
                    "target":{"id":5,"role":"button","name":"Save","states":$states}
                }),
                &[],
                error,
            );
        }
    )+};
}

blocker_tests! {
    element_disabled: Disabled => (ElementDisabled, "element_disabled", ["disabled"]),
    element_hidden: Hidden => (ElementHidden, "element_hidden", ["hidden"]),
    element_readonly: ReadOnly => (ElementReadonly, "element_readonly", ["readonly"]),
    element_zero_size: NoSize => (ElementZeroSize, "element_zero_size", []),
    element_not_pressable: Unpressable => (ElementNotPressable, "element_not_pressable", []),
}

#[test]
fn not_editable_carries_the_target() {
    let legacy = crate::act::element_errors::not_editable(20, None);
    assert_refusal(
        target_refusal(&legacy, &Action::Fill { text: "new".into() }),
        RefusalCode::CdpNotEditable,
        json!({
            "kind":"cdp_not_editable","backend_node_id":20,
            "target":{"id":5,"role":"button","name":"Save","states":[]}
        }),
        &[],
        legacy,
    );
}

#[test]
fn option_unavailable_keeps_the_legacy_disabled_option_error() {
    let legacy = AppError::new(
        ErrorCode::ActionFailed,
        "option 'XL' is disabled; options: S, XL",
    )
    .with_details(json!({
        "kind":"cdp_option_unavailable","reason":"disabled_option","matches":["XL"],
        "options":null,"all_options":["S","XL"],"options_total":2
    }));
    assert_refusal(
        target_refusal(
            &legacy,
            &Action::Select {
                option: "XL".into(),
            },
        ),
        RefusalCode::CdpOptionUnavailable,
        json!({
            "kind":"cdp_option_unavailable","reason":"disabled_option","matches":["XL"],
            "query":"XL","options":["S","XL"],"all_options":["S","XL"],"options_total":2,
            "target":{"id":5,"role":"button","name":"Save","states":[]}
        }),
        &[],
        legacy,
    );
}

#[test]
fn option_ambiguous_keeps_option_labels_and_matches() {
    let legacy = AppError::new(ErrorCode::AmbiguousTarget, "two options").with_details(json!({
        "kind":"cdp_option_ambiguous","reason":"ambiguous","matches":["M","M/L"],
        "options":["M","M/L"],"all_options":["S","M","M/L"],"options_total":3
    }));
    assert_refusal(
        target_refusal(&legacy, &Action::Select { option: "M".into() }),
        RefusalCode::CdpOptionAmbiguous,
        json!({
            "kind":"cdp_option_ambiguous","reason":"ambiguous","matches":["M","M/L"],
            "query":"M","options":["M","M/L"],"all_options":["S","M","M/L"],"options_total":3,
            "target":{"id":5,"role":"button","name":"Save","states":[]}
        }),
        &[],
        legacy,
    );
}

#[test]
fn stale_ref_keeps_target_identity_without_fabricating_a_surface_ref() {
    let legacy = AppError::stale_ref_because("{ref} changed since its snapshot{fresh}")
        .with_details(json!({"kind":"cdp_node_drift"}));
    assert_refusal(
        target_refusal(&legacy, &CLICK),
        RefusalCode::StaleRef,
        json!({"kind":"cdp_node_drift","target":{"id":5,"role":"button","name":"Save","states":[]}}),
        &[],
        legacy,
    );
}

#[test]
fn deadline_before_send_needs_no_new_formatter_fields() {
    let legacy = AppError::timeout("Operation exceeded its deadline")
        .with_details(json!({"kind":"deadline","timeout_ms":0,"elapsed_ms":0}));
    assert_refusal(
        ActionDetails::new(&Target::Page, &CLICK).enrich(refusals::refusal(legacy.clone())),
        RefusalCode::DeadlineBeforeSend,
        json!({"kind":"deadline","timeout_ms":0,"elapsed_ms":0}),
        &[],
        legacy,
    );
}

#[test]
fn node_gone_keeps_the_target() {
    let legacy = crate::act::element_errors::stale(&token(20), "No node found");
    assert_refusal(
        target_refusal(&legacy, &CLICK),
        RefusalCode::CdpNodeGone,
        json!({
            "kind":"cdp_node_gone","backend_node_id":20,
            "target":{"id":5,"role":"button","name":"Save","states":[]}
        }),
        &[],
        legacy,
    );
}

#[test]
fn click_intercepted_uses_only_an_existing_control_id() {
    let blocker = token(30);
    let id = control_id(&blocker);
    let legacy = AppError::new(
        ErrorCode::ActionFailed,
        "Another element covers DOM node 20",
    )
    .with_details(json!({"kind":"cdp_click_intercepted","hit_backend_node_id":30}));
    let mut refusal = target_refusal(&legacy, &CLICK);
    set_intercepting_control(
        &mut refusal,
        Some(&token(20)),
        Some(&[(id, blocker)].into()),
    );
    assert_refusal(
        refusal,
        RefusalCode::CdpClickIntercepted,
        json!({
            "kind":"cdp_click_intercepted","hit_backend_node_id":30,
            "target":{"id":5,"role":"button","name":"Save","states":[]}
        }),
        &[id],
        legacy,
    );
}
