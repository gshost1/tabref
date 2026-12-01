use serde_json::json;
use tabref_core::{AppError, Deadline};

use super::CdpConnection;
use crate::{CdpTransport, transport_timeout};

struct StalledWrite;

impl CdpTransport for StalledWrite {
    fn send_text(&mut self, _text: &str, _deadline: Deadline) -> Result<(), AppError> {
        Err(transport_timeout("the write stalled"))
    }

    fn receive_text(&mut self, _deadline: Deadline) -> Result<String, AppError> {
        Err(transport_timeout("nothing to read"))
    }
}

#[test]
fn an_input_whose_send_fails_still_counts_as_possibly_sent() {
    let mut connection = CdpConnection::new(Box::new(StalledWrite));

    let sent = connection.send(
        "Input.dispatchMouseEvent",
        json!({ "type": "mousePressed", "x": 1, "y": 1 }),
        Some("S1"),
        Deadline::after(1_000).unwrap(),
    );

    assert!(sent.is_err());
    assert_eq!(connection.input_sends(), 1);
}
