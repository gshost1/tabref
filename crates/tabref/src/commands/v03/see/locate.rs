use serde_json::json;
use std::collections::{HashMap, HashSet};
use tabref_core::contract::{
    Block, BlockKind, Control, Item, NodeId, PageModel, Refusal, RefusalCode, Target,
    role_words::role_word,
};
use tabref_page::{ScopeKind, squash};

#[allow(clippy::result_large_err)]
pub(super) fn resolve(model: &PageModel, target: &Target) -> Result<NodeId, Refusal> {
    use RefusalCode::*;
    let refuse = |code, details, candidates| Refusal {
        code,
        details,
        candidates,
        legacy: None,
    };
    let Target::Locate(locator) = target else {
        return Err(refuse(
            TargetKind,
            json!({"verb": "see", "target_kind": "that target"}),
            vec![],
        ));
    };
    let scope = locator
        .scope
        .as_ref()
        .map(|text| json!({"kind": locator.scope_kind, "text": text}));
    let mut details = json!({"query": locator.describe(), "query_parts": {
        "role": locator.role, "name": locator.name, "nth": locator.nth, "scope": scope,
    }});
    if let Some(scope) = &locator.scope {
        details["scope"] = json!(scope);
    }
    let mut failure = |code, kind, candidates: &[&Control]| {
        details["kind"] = json!(kind);
        if matches!(code, LocateNotFound | LocateAmbiguous) {
            details["candidates"] = json!(
                candidates
                    .iter()
                    .map(|control| json!({
                        "id": control.id, "role": control.role,
                        "name": (!control.name.is_empty()).then_some(&control.name),
                        "states": control.states,
                    }))
                    .collect::<Vec<_>>()
            );
        }
        refuse(
            code,
            std::mem::take(&mut details),
            candidates.iter().map(|control| control.id).collect(),
        )
    };
    let mut entries = Vec::new();
    let mut records = HashMap::new();
    for root in [&model.dialogs, &model.body] {
        visit(root, false, None, &mut entries, &mut records);
    }
    let anchors = if let Some(scope) = &locator.scope {
        let name = normalize(scope);
        let mut anchors = entries
            .iter()
            .enumerate()
            .filter_map(|(position, entry)| {
                let text = normalize(entry.text);
                let rank = if text == name {
                    0
                } else if text.contains(&name) {
                    1
                } else {
                    return None;
                };
                Some((rank, position, entry.record))
            })
            .collect::<Vec<_>>();
        let Some(best) = anchors.iter().map(|anchor| anchor.0).min() else {
            return Err(failure(LocateScopeNotFound, "locate_scope_not_found", &[]));
        };
        anchors.retain(|anchor| anchor.0 == best);
        anchors
    } else {
        vec![]
    };
    let roles = locator.role.as_deref().and_then(role_word);
    let name = locator.name.as_deref().map(normalize);
    let mut ranked = entries
        .iter()
        .enumerate()
        .filter_map(|(position, entry)| {
            let control = entry.control?;
            if let Some(roles) = roles
                && !roles.contains(&control.role.as_str())
            {
                return None;
            }
            let distance = if anchors.is_empty() {
                0
            } else {
                anchors
                    .iter()
                    .filter(|&&(_, anchor, record)| match locator.scope_kind {
                        ScopeKind::Within => {
                            record.is_some_and(|id| records[&id].contains(&position))
                        }
                        ScopeKind::Before => position < anchor,
                        ScopeKind::After => position > anchor,
                    })
                    .map(|&(_, anchor, _)| position.abs_diff(anchor))
                    .min()?
            };
            let current = normalize(&control.name);
            let rank = match name.as_deref() {
                None => 0,
                Some(name) if current == name => 0,
                Some(name) if current.starts_with(name) => 1,
                Some(name) if current.contains(name) => 2,
                _ => return None,
            };
            Some((rank, distance, control))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|&(rank, distance, _)| (rank, distance));
    let Some(&(best, distance, _)) = ranked.first() else {
        if locator.scope_kind == ScopeKind::Within && !anchors.is_empty() {
            return Err(failure(LocateNotInRecord, "locate_not_in_record", &[]));
        }
        let query = locator
            .name
            .as_deref()
            .or(locator.role.as_deref())
            .unwrap_or_default();
        let closest = closest(query, &entries);
        let mut refusal = failure(LocateNotFound, "locate_not_found", &closest);
        refusal.details["count"] = json!(0);
        refusal.details["closest"] = labels(&closest);
        return Err(refusal);
    };
    let candidates = ranked
        .into_iter()
        .take_while(|&(rank, near, _)| rank == best && (locator.nth.is_some() || near == distance))
        .map(|(_, _, control)| control)
        .collect::<Vec<_>>();
    let count = candidates.len();
    if let Some(nth) = locator.nth {
        let mut query = locator.clone();
        query.nth = None;
        return candidates
            .get(nth - 1)
            .map(|control| control.id)
            .ok_or_else(|| {
                let mut refusal = failure(LocateNthOutOfRange, "locate_nth_out_of_range", &[]);
                refusal.details["query"] = json!(query.describe());
                refusal.details["nth"] = json!(nth);
                refusal.details["count"] = json!(count);
                refusal.details["matches"] = json!(count);
                refusal
            });
    }
    if let [control] = candidates.as_slice() {
        return Ok(control.id);
    }
    let mut refusal = failure(LocateAmbiguous, "locate_ambiguous", &candidates);
    refusal.details["count"] = json!(count);
    refusal.details["matches"] = labels(&candidates);
    Err(refusal)
}

fn normalize(text: &str) -> String {
    squash(text).to_lowercase()
}

struct Entry<'a> {
    text: &'a str,
    control: Option<&'a Control>,
    record: Option<NodeId>,
}

fn visit<'a>(
    block: &'a Block,
    nested: bool,
    row: Option<NodeId>,
    entries: &mut Vec<Entry<'a>>,
    records: &mut HashMap<NodeId, std::ops::Range<usize>>,
) {
    let start = entries.len();
    let row = if block.kind == BlockKind::Row {
        Some(block.id)
    } else {
        row
    };
    let record = row.or(nested.then_some(block.id));
    if let Some(label) = &block.label {
        entries.push(Entry {
            text: label,
            control: None,
            record,
        });
    }
    for item in &block.items {
        match item {
            Item::Control(control) => entries.push(Entry {
                text: &control.name,
                control: Some(control),
                record,
            }),
            Item::Text { text, .. } => entries.push(Entry {
                text,
                control: None,
                record,
            }),
            Item::Block(child) => visit(child, true, row, entries, records),
            _ => {}
        }
    }
    records.insert(block.id, start..entries.len());
}

fn labels(controls: &[&Control]) -> serde_json::Value {
    json!(
        controls
            .iter()
            .map(|control| {
                if control.name.is_empty() {
                    control.role.clone()
                } else {
                    format!("{} {:?}", control.role, control.name)
                }
            })
            .collect::<Vec<_>>()
    )
}

fn closest<'a>(query: &str, entries: &[Entry<'a>]) -> Vec<&'a Control> {
    let query = normalize(query);
    let mut ranked: Vec<_> = entries
        .iter()
        .filter_map(|entry| {
            let control = entry.control?;
            let name = normalize(entry.text);
            let score = similarity(&query, &name);
            (score >= 0.25).then_some((score, control))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter_map(|(_, control)| seen.insert(&control.name).then_some(control))
        .take(3)
        .collect()
}

fn similarity(query: &str, name: &str) -> f64 {
    if query.is_empty() || name.is_empty() {
        return 0.0;
    }
    let (short, long) = if query.len() <= name.len() {
        (query, name)
    } else {
        (name, query)
    };
    if long.contains(short) {
        return 0.6 + 0.4 * short.chars().count() as f64 / long.chars().count() as f64;
    }
    fn pairs(text: &str) -> Vec<[char; 2]> {
        text.chars()
            .zip(text.chars().skip(1))
            .map(|(a, b)| [a, b])
            .collect()
    }
    let (left, mut right) = (pairs(query), pairs(name));
    let total = left.len() + right.len();
    if total == 0 {
        return 0.0;
    }
    let shared = left
        .into_iter()
        .filter(|pair| {
            if let Some(index) = right.iter().position(|other| other == pair) {
                right.swap_remove(index);
                true
            } else {
                false
            }
        })
        .count();
    2.0 * shared as f64 / total as f64
}
