use serde_json::json;
use tabref_cdp::{CdpTransport, ScriptedTransport};
use tabref_core::contract::{
    ActOptions, Action, Delivery, Engine, EngineConfig, Readback, ScrollTo, Target,
};

use super::{AppError, Deadline, LegacyEngine};
use crate::CdpConnection;
use crate::act::act_fixture::session;

struct TimeoutOnSilence(ScriptedTransport);

impl CdpTransport for TimeoutOnSilence {
    fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
        self.0.send_text(text, deadline)
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        match self.0.receive_text(deadline) {
            Err(error) if tabref_cdp::is_timeout(&error) => {
                std::thread::sleep(deadline.remaining());
                Err(deadline.timeout_error())
            }
            result => result,
        }
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        self.0.poll_text()
    }
}

#[test]
fn a_step_that_exhausts_the_deadline_caps_the_loop_on_step_one_or_five() {
    for (completed, action) in [
        (0, ScrollTo::End { dx: 0.0, dy: 1.0 }),
        (
            4,
            ScrollTo::Until {
                dx: 0.0,
                dy: 1.0,
                text: "marker".into(),
            },
        ),
    ] {
        let until = matches!(action, ScrollTo::Until { .. });
        let mut transport = ScriptedTransport::new();
        if until {
            transport = transport.expect("Runtime.evaluate", json!({"result":{"value":false}}));
        }
        for _ in 0..completed {
            transport = transport.expect(
                "Runtime.evaluate",
                json!({"result":{"value":{"moved":true,"movedPx":1}}}),
            );
            if until {
                transport = transport.expect("Runtime.evaluate", json!({"result":{"value":false}}));
            }
        }
        let transport = transport.expect_silence("Runtime.evaluate");
        let mut connection = CdpConnection::new(Box::new(TimeoutOnSilence(transport)));
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = session().target_id;
        engine.adopt_session(&tab, session());
        let outcome = engine
            .act(
                &tab,
                Target::Page,
                Action::Scroll(action),
                ActOptions::default(),
                Deadline::after(150).unwrap(),
            )
            .unwrap();
        assert_eq!(engine.connection.input_sends(), u64::from(completed) + 1);
        assert!(matches!(outcome.delivery, Delivery::Delivered { .. }));
        assert_eq!(
            outcome.readback,
            Some(Readback::Scroll {
                moved_px: i32::try_from(completed).unwrap(),
                at_end: false,
                site: "page".into()
            })
        );
        let report = outcome.legacy.unwrap();
        assert!(report.error.is_none());
        let head = report.scroll_head.unwrap();
        assert_eq!(head.steps, completed);
        assert!(head.capped);
        assert!(!head.found);
        assert!(!head.end_confirmed);
    }
}
