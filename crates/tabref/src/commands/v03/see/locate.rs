use serde_json::json;
use tabref_core::contract::{
    Block, Control, Item, NodeId, PageModel, Refusal, RefusalCode, Target, role_words::role_word,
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
    let query = locator.describe();
    let mut entries = Vec::new();
    for root in [&model.dialogs, &model.body] {
        visit(root, &mut entries);
    }
    let anchors = if let Some(scope) = &locator.scope {
        let name = normalize(scope);
        let anchors = entries
            .iter()
            .enumerate()
            .filter_map(|(position, (text, _))| normalize(text).contains(&name).then_some(position))
            .collect::<Vec<_>>();
        if anchors.is_empty() {
            return Err(refuse(
                LocateScopeNotFound,
                json!({"query": query, "scope": scope}),
                vec![],
            ));
        }
        anchors
    } else {
        vec![]
    };
    let roles = locator.role.as_deref().and_then(role_word);
    let name = locator.name.as_deref().map(normalize);
    let mut ranked = entries
        .into_iter()
        .enumerate()
        .filter_map(|(position, (_, control))| {
            let control = control?;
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
                    .filter(|&&anchor| match locator.scope_kind {
                        ScopeKind::Within => true,
                        ScopeKind::Before => position < anchor,
                        ScopeKind::After => position > anchor,
                    })
                    .map(|&anchor| position.abs_diff(anchor))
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
            Some((rank, distance, control.id))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|&(rank, distance, _)| (rank, distance));
    let Some(&(best, distance, _)) = ranked.first() else {
        return Err(refuse(LocateNotFound, json!({"query": query}), vec![]));
    };
    let candidates = ranked
        .into_iter()
        .take_while(|&(rank, near, _)| rank == best && (locator.nth.is_some() || near == distance))
        .map(|(_, _, id)| id)
        .collect::<Vec<_>>();
    let count = candidates.len();
    if let Some(nth) = locator.nth {
        let mut query = locator.clone();
        query.nth = None;
        return candidates.get(nth - 1).copied().ok_or_else(|| {
            refuse(
                LocateNthOutOfRange,
                json!({"query": query.describe(), "nth": nth, "count": count}),
                vec![],
            )
        });
    }
    if let [id] = candidates.as_slice() {
        return Ok(*id);
    }
    let details = candidates
        .iter()
        .map(|id| json!({"id": id}))
        .collect::<Vec<_>>();
    Err(refuse(
        LocateAmbiguous,
        json!({"query": query, "count": count, "candidates": details}),
        candidates,
    ))
}

fn normalize(text: &str) -> String {
    squash(text).to_lowercase()
}

fn visit<'a>(block: &'a Block, entries: &mut Vec<(&'a str, Option<&'a Control>)>) {
    if let Some(label) = &block.label {
        entries.push((label, None));
    }
    for item in &block.items {
        match item {
            Item::Control(control) => entries.push((&control.name, Some(control))),
            Item::Text { text, .. } => entries.push((text, None)),
            Item::Block(block) => visit(block, entries),
            _ => {}
        }
    }
}
