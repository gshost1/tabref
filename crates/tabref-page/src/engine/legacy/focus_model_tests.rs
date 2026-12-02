use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{Engine, EngineConfig, Item};

use super::{LegacyEngine, outline_of};
use crate::act::act_fixture::{deadline, session};
use crate::tree::snapshot_fixture::main_frame_only;
use crate::{CdpConnection, PageOutline, build_outline};

#[test]
fn ax_focus_is_first_in_the_model_and_absent_from_the_legacy_outline() {
    let focused_outline = assert_focus_projection(true);
    let unfocused_outline = assert_focus_projection(false);
    assert_eq!(focused_outline, unfocused_outline);
}

fn assert_focus_projection(focused: bool) -> PageOutline {
    let transport = capture_textbox(ScriptedTransport::new(), focused).expect(
        "Target.getTargetInfo",
        json!({"targetInfo":{"title":"Test"}}),
    );
    let transport = capture_textbox(transport, focused);
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    let look = engine.look(&tab, None, None, deadline()).unwrap();
    let mut items: Vec<_> = look.model.body.items.iter().collect();
    let control = loop {
        match items.pop().expect("look should contain a textbox") {
            Item::Block(block) => items.extend(&block.items),
            Item::Control(control) => break control,
            _ => {}
        }
    };
    assert_eq!(control.name, "Filter shipments");
    if focused {
        assert_eq!(control.states, ["focused", "type=email"]);
    } else {
        assert_eq!(control.states, ["type=email"]);
    }
    let capture = engine.capture(&tab, deadline()).unwrap();
    let direct = build_outline(&capture.input);
    assert_eq!(
        outline_of(&look.model, |id| engine.tokens[&tab]
            .get(&id)
            .map(ToString::to_string)),
        direct
    );
    direct
}

fn capture_textbox(transport: ScriptedTransport, focused: bool) -> ScriptedTransport {
    transport
        .expect("Target.setAutoAttach", json!({}))
        .expect("Page.getFrameTree", main_frame_only())
        .expect(
            "DOMSnapshot.captureSnapshot",
            json!({
                "strings":["#document","INPUT","MAIN","block","visible","static","type","email"],
                "documents":[{
                    "frameId":2,
                    "nodes":{
                        "parentIndex":[-1,0],"nodeType":[9,1],"nodeName":[0,1],
                        "backendNodeId":[1,20],"attributes":[[],[6,7]]
                    },
                    "layout":{"nodeIndex":[1],"bounds":[[0,0,160,20]],"styles":[[3,4,5]]}
                }]
            }),
        )
        .expect(
            "Accessibility.getFullAXTree",
            json!({"nodes":[
                {"nodeId":"1","backendDOMNodeId":1,"role":{"value":"RootWebArea"},"childIds":["2"]},
                {"nodeId":"2","backendDOMNodeId":20,"role":{"value":"textbox"},
                 "name":{"value":"Filter shipments"},
                 "properties":[{"name":"focused","value":{"type":"booleanOrUndefined","value":focused}}]}
            ]}),
        )
        .expect("Target.setAutoAttach", json!({}))
        .expect(
            "Page.getLayoutMetrics",
            json!({"cssLayoutViewport":{"clientWidth":800,"clientHeight":600}}),
        )
}
