use serde_json::Value;
use tabref_cdp::FrameEntry;

use crate::secret_memory::forget_gone_documents;

/// Puts on each document of a `DOMSnapshot.captureSnapshot` reply of tab
/// `target_id` the loader id of its frame (as `loaderId`, which the
/// capture does not carry), from the tab's `frames`, so a secret field is
/// remembered for its own document. The tab's remembered fields of
/// documents not among `frames` are forgotten.
pub(crate) fn tag_loaders(capture: &mut Value, target_id: &str, frames: &[FrameEntry]) {
    forget_gone_documents(
        target_id,
        frames.iter().map(|frame| frame.loader_id.as_str()),
    );
    let strings: Vec<String> = capture
        .get("strings")
        .and_then(Value::as_array)
        .map(|strings| {
            strings
                .iter()
                .map(|text| text.as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let Some(documents) = capture.get_mut("documents").and_then(Value::as_array_mut) else {
        return;
    };
    for document in documents {
        let frame_id = document
            .get("frameId")
            .and_then(Value::as_u64)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| strings.get(index));
        let loader = frame_id.and_then(|frame_id| {
            frames
                .iter()
                .find(|frame| &frame.frame_id == frame_id)
                .map(|frame| frame.loader_id.clone())
        });
        if let (Some(loader), Some(fields)) = (loader, document.as_object_mut()) {
            fields.insert("loaderId".to_owned(), Value::String(loader));
        }
    }
}

#[cfg(test)]
#[path = "capture_loaders_tests.rs"]
mod tests;
