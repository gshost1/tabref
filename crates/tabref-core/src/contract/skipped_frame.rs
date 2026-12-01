use serde::{Deserialize, Serialize, Serializer};

use super::frame_skip_reason::FrameSkipReason;
use crate::redact_url;

/// A frame left out of a snapshot: its frame (or iframe target) id, the
/// address it showed when known, why, and whether it is an out-of-process
/// iframe (its own target, which a DOM view cannot see into without it). A
/// view can fold these into one line such as "3 frames skipped (2 tiny, 1
/// timed out)". Its address is serialized with its secrets redacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFrame {
    pub frame_id: String,
    #[serde(serialize_with = "redacted")]
    pub url: String,
    pub reason: FrameSkipReason,
    pub out_of_process: bool,
}

fn redacted<S: Serializer>(url: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&redact_url(url))
}
