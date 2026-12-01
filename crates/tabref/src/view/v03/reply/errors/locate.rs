use std::fmt::Write as _;

use serde_json::Value;
use tabref_core::contract::{BlockKind, Refusal, RefusalCode};

use super::{
    ErrorText, Node, RefusalContext, escape_brackets, find, line, quote_label, squash, token,
};

const MAX_AMBIGUOUS_TOKENS: usize = 3;

pub(super) fn display(
    refusal: &Refusal,
    context: &mut RefusalContext<'_>,
    show_update: &mut bool,
) -> Option<ErrorText> {
    let query = refusal.details.get("query")?.as_str()?;
    let block = refusal.details["kind"] == "block";
    let ambiguous = refusal.code == RefusalCode::LocateAmbiguous;
    let limit = if ambiguous {
        MAX_AMBIGUOUS_TOKENS
    } else {
        usize::MAX
    };
    let mut tokens = refusal
        .candidates
        .iter()
        .filter_map(|id| {
            match find(&context.model.body, *id).or_else(|| find(&context.model.dialogs, *id)) {
                Some(Node::Control(control)) if !block => Some(token(context, control).0),
                Some(Node::Block(block)) => Some(block_token(
                    &block.kind,
                    block.label.as_deref().unwrap_or_default(),
                )),
                _ => {
                    let entry = refusal.details["candidates"]
                        .as_array()?
                        .iter()
                        .find(|entry| entry["id"].as_u64() == Some(id.0))?;
                    if block {
                        let kind: BlockKind = serde_json::from_value(entry["kind"].clone()).ok()?;
                        Some(block_token(&kind, entry["label"].as_str()?))
                    } else {
                        Some(format!(
                            "[{}]",
                            escape_brackets(&squash(&format!(
                                "{} {}",
                                entry["role"].as_str()?,
                                entry["name"].as_str().unwrap_or_default()
                            )))
                        ))
                    }
                }
            }
        })
        .take(limit)
        .collect::<Vec<_>>();
    let count = refusal
        .details
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(refusal.candidates.len() as u64);
    if ambiguous && count > tokens.len() as u64 {
        tokens.push(format!("… {} more", count - tokens.len() as u64));
    }
    let candidates = tokens.join(", ");
    Some(match (ambiguous, block) {
        (false, true) => line(
            format!(
                "no scrollable block is labelled {}",
                quote_label(query).text
            ),
            None,
        ),
        (true, true) => line(
            format!(
                "{count} blocks are labelled {}: {candidates}",
                quote_label(query).text
            ),
            Some("tabref do scroll down <ref of a control inside it>"),
        ),
        (false, false) => {
            let mut message = format!("no control matches {}", escape_brackets(query));
            if candidates.is_empty() {
                *show_update = true;
            } else {
                let _ = write!(message, "; closest: {candidates}");
            }
            line(message, None)
        }
        (true, false) => line(
            format!(
                "{count} controls match {}: {candidates}",
                escape_brackets(query)
            ),
            Some("add nth N or in \"<text near it>\""),
        ),
    })
}

fn block_token(kind: &BlockKind, label: &str) -> String {
    let kind = match kind {
        BlockKind::Landmark(kind) => kind,
        BlockKind::List => "list",
        BlockKind::Table => "table",
        _ => "block",
    };
    format!("[{kind} {}]", escape_brackets(&squash(label)))
}
