use serde_json::{Value, json};
use tabref_core::AppError;
use tabref_page::{OutlineInput, PageInfo, capture_dom, page_text};

use super::bot_check::bot_check_view;
use super::outline_source::outline_input;
use super::page_view::page_view;
use super::view_mode::ViewMode;
use super::view_options::ViewOptions;
use super::view_scope::ViewScope;
use super::view_subject::ViewSubject;
use crate::output::outcome::Outcome;
use crate::output::page_report::page_report;
use crate::output::url_secrets::{redact_url, shown_title};
use crate::session::Session;
use crate::session::captured_snapshot::CapturedSnapshot;

/// The page view of a snapshot just taken: its refs, the page's DOM read
/// beside it, printed as `options` and `scope` say.
pub(crate) fn snapshot_view(
    session: &mut Session,
    captured: &CapturedSnapshot,
    options: &ViewOptions,
    scope: &ViewScope,
) -> Result<Outcome, AppError> {
    snapshot_report(
        captured,
        outline_input(session, Some(captured)),
        options,
        scope,
    )
}

fn snapshot_report(
    captured: &CapturedSnapshot,
    input: Result<OutlineInput, AppError>,
    options: &ViewOptions,
    scope: &ViewScope,
) -> Result<Outcome, AppError> {
    let mut report = match input {
        Ok(input) => {
            let subject = ViewSubject {
                info: &captured.info,
                snapshot_id: Some(&captured.snapshot_id),
                ref_count: captured.ref_count,
                skipped_frames: &captured.skipped_frames,
            };
            page_view(&subject, &input, options, scope)?
        }
        Err(error) => {
            let mut report = page_report(captured, ViewMode::Interactive);
            report.push_line(&format!(
                "note: the page view failed ({}), so this is the accessibility view",
                error.message
            ));
            report
        }
    };
    report.data["origin"] = captured.origin.as_ref().map_or(Value::Null, |origin| {
        json!({
            "target_id": origin.target_id,
            "frame_id": origin.frame_id,
            "loader_id": origin.loader_id,
            "url": redact_url(&origin.url),
        })
    });
    Ok(report)
}

/// The page view without a new snapshot, for reading: no refs, so nothing
/// of the snapshot store changes. The DOM is the daemon's last capture when
/// the page has provably not changed since.
pub(crate) fn reading_view(
    session: &mut Session,
    options: &ViewOptions,
    scope: &ViewScope,
) -> Result<Outcome, AppError> {
    let page = session.page()?;
    let deadline = session.deadline();
    let info = PageInfo::read(session.connection(), &page.target_id, deadline)?;
    let kept = session.reusable_capture();
    let input = match outline_input(session, kept.as_deref()) {
        Ok(mut input) => {
            input.refs.clear();
            input
        }
        Err(error) => return text_fallback(session, &info, &error),
    };
    let options = ViewOptions {
        page_url: info.url.clone(),
        ..options.clone()
    };
    let subject = ViewSubject {
        info: &info,
        snapshot_id: None,
        ref_count: 0,
        skipped_frames: &[],
    };
    page_view(&subject, &input, &options, scope)
}

const FALLBACK_TEXT: usize = 24_000;

/// Field reads use a direct element query. Check the top-level page for
/// a challenge without replacing the field result or allocating refs.
pub(crate) fn annotate_field_read(session: &mut Session, report: &mut Outcome) {
    let Ok(page) = session.page() else {
        return;
    };
    if let Some(captured) = session.reusable_capture()
        && let Some(document) = captured
            .dom(&page.target_id)
            .and_then(|trees| trees.first())
    {
        bot_check_view(&captured.info, Some(document), report);
        return;
    }
    let deadline = session.deadline();
    if let Ok(info) = PageInfo::read(session.connection(), &page.target_id, deadline)
        && let Ok(trees) = capture_dom(session.connection(), &page, deadline)
    {
        bot_check_view(&info, trees.first(), report);
    }
}

/// The page's rendered text, when the DOM capture behind the reading view
/// fails.
fn text_fallback(
    session: &mut Session,
    info: &PageInfo,
    error: &AppError,
) -> Result<Outcome, AppError> {
    let page = session.page()?;
    let deadline = session.deadline();
    let (text, cut) = page_text(session.connection(), &page, FALLBACK_TEXT, deadline)?;
    let mut out = format!(
        "page {} {}\n{text}",
        super::node_line::quote_text(&shown_title(&info.title, &info.url)),
        redact_url(&info.url)
    );
    out.push_str(&format!(
        "\nnote: the reading view failed ({}), so this is the page's plain text",
        error.message
    ));
    if cut {
        out.push_str(&format!(
            "\n-- cut at {FALLBACK_TEXT} characters; more: tabref find <text>"
        ));
    }
    Ok(Outcome::new(
        out,
        json!({
            "url": redact_url(&info.url),
            "title": shown_title(&info.title, &info.url),
            "text": text,
            "truncated": cut,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::captured_snapshot::SnapshotOrigin;

    #[test]
    fn accessibility_fallback_reports_the_frame_tree_origin_not_the_target_info_url() {
        let mut captured = CapturedSnapshot::empty_fixture();
        captured.info.url = "https://example.test/new".into();
        captured.origin = Some(SnapshotOrigin {
            target_id: "target".into(),
            frame_id: "frame".into(),
            loader_id: "document".into(),
            url: "https://example.test/old?token=fixture".into(),
        });
        let report = snapshot_report(
            &captured,
            Err(AppError::invalid_args("DOM capture unavailable")),
            &ViewOptions::snap(&captured.info.url, false, Default::default()),
            &ViewScope::Page,
        )
        .unwrap();
        assert!(report.text.contains("this is the accessibility view"));
        assert_eq!(report.data["url"], "https://example.test/new");
        assert_eq!(report.data["ref_count"], 0);
        assert_eq!(
            report.data["origin"],
            json!({
                "target_id": "target", "frame_id": "frame", "loader_id": "document",
                "url": "https://example.test/old?token=REDACTED"
            })
        );
    }

    #[test]
    fn a_snapshot_without_a_document_identity_reports_an_explicit_null() {
        let captured = CapturedSnapshot::empty_fixture();
        let report = snapshot_report(
            &captured,
            Ok(OutlineInput::default()),
            &ViewOptions::snap("", false, Default::default()),
            &ViewScope::Page,
        )
        .unwrap();
        assert_eq!(report.data.get("origin"), Some(&Value::Null));
    }
}
