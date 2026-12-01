use serde_json::json;
use tabref_cdp::{CdpTransport, ScriptedTransport};
use tabref_core::{
    AppError, Deadline,
    contract::{ActOptions, Action, Delivery, Engine, NodeId, Target},
};

use crate::CdpConnection;
use crate::act::act_fixture::{deadline, proven, session};

#[test]
fn mirror_press_socket_drop_after_dom_focus_is_uncertain() {
    struct DropOnPoll(ScriptedTransport);

    impl CdpTransport for DropOnPoll {
        fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
            self.0.send_text(text, deadline)
        }

        fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
            self.0.receive_text(deadline)
        }

        fn poll_text(&mut self) -> Result<Option<String>, AppError> {
            Err(tabref_cdp::transport_closed("socket dropped after focus"))
        }
    }

    let transport = proven(super::action_tests::ready(proven(ScriptedTransport::new())))
        .expect("DOM.focus", json!({}))
        .expect("Browser.setDownloadBehavior", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(Box::new(DropOnPoll(transport)));
    let mut engine = super::action_tests::engine_with_id(&mut connection);
    engine.mirror_action = true;
    let result = engine
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Press {
                key: "Enter".into(),
                in_target: true,
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(matches!(result.delivery, Delivery::Uncertain { .. }));
    assert_eq!(engine.connection.input_sends(), 1);
    assert!(
        sent.lock()
            .unwrap()
            .iter()
            .any(|call| call["method"] == "DOM.focus")
    );
}
