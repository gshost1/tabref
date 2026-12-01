use tabref_core::{AppError, DeliverySemantics, ErrorCode};
use tabref_page::{FileInputVia, UploadOutcome};

use super::{css_explained, summary, upload_report_error};

#[test]
fn rejected_upload_preserves_the_direct_delivery_status() {
    let mut direct = tabref_cdp::target_gone("DOM.setFileInputFiles", "Target closed");
    direct.message = format!("Setting files on File failed: {}", direct.message);
    let mut rewritten = direct
        .clone()
        .with_disposition(DeliverySemantics::uncertain());
    rewritten.message = format!("the action was delivered, but {}", direct.message);
    rewritten.suggestion =
        Some("Do not repeat it; run tabref snap or tabref tabs to see where it led".into());
    rewritten.details.as_mut().unwrap()["report_error"] = serde_json::json!("report note");
    let restored = upload_report_error(rewritten);
    assert_eq!(restored.message, direct.message);
    assert_eq!(restored.disposition, direct.disposition);
    assert_eq!(restored.suggestion, direct.suggestion);
    assert_eq!(restored.details, direct.details);
    assert_eq!(restored.platform_detail, direct.platform_detail);
}

fn outcome(via: FileInputVia, hidden: bool) -> UploadOutcome {
    UploadOutcome {
        files: vec!["a.txt".into(), "b.txt".into()],
        page_reports_requested_files: true,
        input: "input.dz-hidden-input".into(),
        hidden,
        via,
    }
}

#[test]
fn the_line_names_a_hidden_input_found_behind_the_target() {
    assert_eq!(
        summary(
            &outcome(FileInputVia::Nearest, true),
            "\"select more files…\""
        ),
        "set files on \"select more files…\" via hidden input.dz-hidden-input (the nearest file input) (page reports: a.txt, b.txt)"
    );
}

#[test]
fn a_file_input_targeted_directly_reads_as_before() {
    assert_eq!(
        summary(&outcome(FileInputVia::Itself, false), "\"File\""),
        "set files on \"File\" (page reports: a.txt, b.txt)"
    );
}

#[test]
fn a_css_target_that_matched_nothing_says_targets_are_refs_or_names() {
    let missing = AppError::new(ErrorCode::ElementNotFound, "no control matches");
    let explained = css_explained(missing, "input[type=file]");
    assert_eq!(explained.code, ErrorCode::ElementNotFound);
    assert!(
        explained
            .message
            .contains("prefix an explicit file input selector with css=")
    );
    let named = css_explained(
        AppError::new(ErrorCode::ElementNotFound, "no control matches"),
        "Attach",
    );
    assert_eq!(named.message, "no control matches");
}
