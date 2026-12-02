use super::{CLICK, block_capture, engine_with_id};
use crate::CdpConnection;
use crate::act::act_fixture::{deadline, session, token};
use crate::engine::legacy::id::element_id;
use serde_json::json;
use tabref_core::contract::{Action, Engine, NodeId, Refusal, RefusalCode, ScrollTo, Target};

const SCROLL: Action = Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 });

fn resolve(
    label: &str,
    action: Option<&Action>,
    second_label: &str,
    scrollable: &[bool],
) -> Result<NodeId, Box<Refusal>> {
    let transport = block_capture(second_label, scrollable);
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let result = engine_with_id(&mut connection)
        .resolve(
            &session().target_id,
            &Target::Block(label.into()),
            action,
            deadline(),
        )
        .map_err(Box::new);
    assert_eq!(connection.input_sends(), 0);
    assert_eq!(
        sent.lock()
            .unwrap()
            .iter()
            .filter(|request| request["method"] == "Runtime.callFunctionOn")
            .count(),
        scrollable.len()
    );
    result
}

fn block_id(backend: i64) -> NodeId {
    let mut token = token(backend);
    token.frame_id = "MAIN".into();
    token.loader_id = "LM".into();
    element_id(&token, "block")
}

#[test]
fn read_and_click_resolve_an_exact_block_without_testing_scrollability() {
    for action in [None, Some(&CLICK)] {
        assert_eq!(
            resolve("Files", action, "Other", &[]).unwrap(),
            block_id(20)
        );
    }
    let error = resolve("files", None, "Other", &[]).unwrap_err();
    assert_eq!(error.code, RefusalCode::LocateNotFound);
    assert!(error.candidates.is_empty());
    assert_eq!(
        error.details,
        json!({"kind":"block","label":"files","query":"files","count":0,"candidates":[]})
    );
}

#[test]
fn read_reports_all_exact_matches_but_scroll_filters_for_scrollability() {
    let error = resolve("Files", None, "Files", &[]).unwrap_err();
    assert_eq!(error.code, RefusalCode::LocateAmbiguous);
    assert_eq!(error.candidates, [block_id(20), block_id(30)]);
    let scroll_error = resolve("Files", Some(&SCROLL), "Files", &[true, true]).unwrap_err();
    assert_eq!(error.details, scroll_error.details);
    assert_eq!(
        resolve("Files", Some(&SCROLL), "Files", &[false, true]).unwrap(),
        block_id(30)
    );
}
