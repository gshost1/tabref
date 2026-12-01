use serde_json::json;
use tabref_cdp::FrameEntry;

use super::tag_loaders;
use crate::secret_memory::{DocKey, note_password_field, was_password_field};

fn frame(frame_id: &str, loader_id: &str) -> FrameEntry {
    FrameEntry {
        frame_id: frame_id.to_owned(),
        parent_id: None,
        loader_id: loader_id.to_owned(),
        url: String::new(),
    }
}

#[test]
fn each_document_gets_its_frame_loader_and_gone_documents_are_forgotten() {
    let mut capture = json!({
        "strings": ["MAIN", "CHILD", "GONE"],
        "documents": [{ "frameId": 0 }, { "frameId": 1 }, { "frameId": 2 }, {}],
    });
    note_password_field(DocKey::new("loaders-tab", Some("old")), 2);
    note_password_field(DocKey::new("loaders-tab", Some("L-main")), 3);
    tag_loaders(
        &mut capture,
        "loaders-tab",
        &[frame("MAIN", "L-main"), frame("CHILD", "L-child")],
    );
    assert_eq!(capture["documents"][0]["loaderId"], "L-main");
    assert_eq!(capture["documents"][1]["loaderId"], "L-child");
    assert!(capture["documents"][2].get("loaderId").is_none());
    assert!(capture["documents"][3].get("loaderId").is_none());
    assert!(!was_password_field(
        DocKey::new("loaders-tab", Some("old")),
        2
    ));
    assert!(was_password_field(
        DocKey::new("loaders-tab", Some("L-main")),
        3
    ));
}
