use serde_json::{Value, json};

use super::capture_loaders::tag_loaders;
use super::dom_display::collect_inline;
use super::dom_facts::DomFacts;
use super::dom_ids::{collect_clickable, collect_dom_ids};
use super::owner_box::collect_owner_boxes;
use super::owner_boxes::OwnerBoxes;
use super::secret_fields::collect_secret_fields;
use crate::outline::dom_parse::CAPTURED_STYLES;
use tabref_cdp::FrameEntry;

/// What one target's DOM capture gives a snapshot: the facts its tree build
/// reads, which nodes it holds and where it laid them out, for frame owners
/// (`None` when the capture had no layout to say), and the capture itself,
/// which the page view reads instead of taking a second one.
#[derive(Debug, Clone, Default)]
pub(crate) struct FrameDom {
    pub(crate) facts: DomFacts,
    pub(crate) boxes: Option<OwnerBoxes>,
    pub(crate) capture: Value,
}

impl FrameDom {
    /// The `DOMSnapshot.captureSnapshot` params, the page view's own:
    /// `display` first, as the inline-text reader expects, then `visibility`
    /// for the owner boxes, then `position`.
    pub(crate) fn capture_params() -> Value {
        json!({ "computedStyles": CAPTURED_STYLES })
    }

    pub(crate) fn from_capture(capture: Value, target_id: &str) -> Self {
        Self {
            facts: DomFacts {
                captured: true,
                ids: collect_dom_ids(&capture),
                clickable: collect_clickable(&capture),
                inline: collect_inline(&capture),
                secret: collect_secret_fields(&capture, target_id),
            },
            boxes: collect_owner_boxes(&capture),
            capture,
        }
    }

    /// Puts the loader id of each document's frame on the capture and
    /// reads its secret fields again by document, once the target's
    /// `frames` are known.
    pub(crate) fn tag_loaders(&mut self, target_id: &str, frames: &[FrameEntry]) {
        tag_loaders(&mut self.capture, target_id, frames);
        self.facts.secret = collect_secret_fields(&self.capture, target_id);
    }
}

#[cfg(test)]
#[path = "frame_dom_tests.rs"]
mod tests;
