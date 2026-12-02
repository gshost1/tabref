use serde_json::{Value, json};
use tabref_core::contract::{Delivery, Refusal, RefusalCode, UncertainCode};
use tabref_core::{AppError, DeliverySemantics, ErrorCode};

pub(in crate::engine) fn target_kind() -> AppError {
    AppError::invalid_args("This action does not accept that kind of target")
        .with_details(serde_json::json!({ "kind": "target_kind" }))
}

pub(in crate::engine) fn with_fresh_marker(mut error: AppError) -> AppError {
    if error.code == ErrorCode::StaleRef {
        error.message.push_str("{fresh}");
    }
    error
}

pub(in crate::engine) fn refusal(error: AppError) -> Refusal {
    let tagged = error
        .kind()
        .and_then(|kind| serde_json::from_value(Value::String(kind.to_owned())).ok());
    let code = if matches!(
        tagged,
        Some(RefusalCode::CdpNodeDrift | RefusalCode::CdpDocumentReplaced)
    ) || (tagged == Some(RefusalCode::CdpNodeGone)
        && error
            .details
            .as_ref()
            .is_some_and(|details| details.get("node_id").is_some()))
    {
        RefusalCode::StaleRef
    } else {
        tagged.unwrap_or_else(|| match error.code {
            ErrorCode::ElementNotFound => RefusalCode::LocateNotFound,
            ErrorCode::AmbiguousTarget => RefusalCode::LocateAmbiguous,
            ErrorCode::StaleRef => RefusalCode::StaleRef,
            ErrorCode::WindowNotFound => RefusalCode::TabNotFound,
            ErrorCode::InvalidArgs => RefusalCode::InvalidArgs,
            ErrorCode::Timeout if error.kind() == Some("deadline") => {
                RefusalCode::DeadlineBeforeSend
            }
            ErrorCode::Timeout => RefusalCode::CdpTimeout,
            ErrorCode::ActionNotSupported => RefusalCode::ActionNotSupported,
            _ => RefusalCode::CdpProtocolError,
        })
    };
    let mut details = error.details.clone().unwrap_or_default();
    if code == RefusalCode::CdpNodeNotRendered
        && let Some(details) = details.as_object_mut()
    {
        details.remove("backend_node_id");
    }
    Refusal {
        code,
        details,
        candidates: Vec::new(),
        legacy: Some(error),
    }
}

pub(in crate::engine) fn delivery_after_input(error: &AppError) -> Delivery {
    if matches!(
        error.disposition,
        DeliverySemantics::DeliveredUnverified | DeliverySemantics::DeliveredVerified
    ) && !error
        .kind()
        .is_some_and(|kind| kind.starts_with("cdp_transport"))
    {
        Delivery::Delivered {
            verified: error.disposition == DeliverySemantics::DeliveredVerified,
        }
    } else {
        uncertain(error)
    }
}

pub(in crate::engine) fn input_error(error: AppError, sent: bool) -> Result<AppError, AppError> {
    if !sent {
        return Err(error);
    }
    Ok(if error.disposition == DeliverySemantics::NotDelivered {
        after_delivery(error.with_disposition(DeliverySemantics::uncertain()))
    } else {
        error
    })
}

pub(in crate::engine) fn uncertain(error: &AppError) -> Delivery {
    let tagged = error
        .kind()
        .and_then(|kind| serde_json::from_value(Value::String(kind.to_owned())).ok());
    Delivery::Uncertain {
        code: tagged.unwrap_or(if error.code == ErrorCode::Timeout {
            UncertainCode::CdpTimeout
        } else {
            UncertainCode::DeliveryUncertain
        }),
        details: error.details.clone().unwrap_or_default(),
    }
}

pub(in crate::engine) fn after_delivery(mut error: AppError) -> AppError {
    if matches!(
        error.disposition,
        DeliverySemantics::NotDelivered | DeliverySemantics::Unknown
    ) {
        error.disposition = DeliverySemantics::delivered_unverified();
    }
    let note = format!(
        "could not read what the action set off ({}); run tabref snap to see it",
        error.message
    );
    let mut details = error.details.take().unwrap_or_else(|| json!({}));
    if let Some(object) = details.as_object_mut() {
        let joined = object
            .get("report_error")
            .and_then(serde_json::Value::as_str)
            .map_or_else(|| note.clone(), |earlier| format!("{earlier}; {note}"));
        object.insert("report_error".into(), json!(joined));
    }
    error.details = Some(details);
    error.message = format!("the action was delivered, but {}", error.message);
    error.suggestion =
        Some("Do not repeat it; run tabref snap or tabref tabs to see where it led".into());
    error
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tabref_core::{AppError, ErrorCode};

    use super::{RefusalCode, refusal};

    #[test]
    fn legacy_errors_keep_codes_and_details() {
        let blocked = crate::Unactionable {
            blocker: crate::Blocker::Disabled,
            detail: "disabled".into(),
            waited_ms: 10,
        }
        .error("button \"Save\"");
        for (error, code) in [
            (AppError::stale_ref("{ref}"), RefusalCode::StaleRef),
            (
                AppError::new(ErrorCode::ElementNotFound, "nothing matches")
                    .with_details(json!({"kind":"locate_not_found","closest":[]})),
                RefusalCode::LocateNotFound,
            ),
            (
                AppError::new(ErrorCode::AmbiguousTarget, "two matches")
                    .with_details(json!({"kind":"locate_ambiguous","count":2})),
                RefusalCode::LocateAmbiguous,
            ),
            (blocked, RefusalCode::ElementDisabled),
        ] {
            let refused = refusal(error.clone());
            assert_eq!(refused.code, code);
            assert_eq!(refused.details, error.details.clone().unwrap_or_default());
            assert_eq!(refused.legacy, Some(error));
        }
    }
}
