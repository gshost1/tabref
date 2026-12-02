use std::collections::{HashMap, HashSet};

use tabref_core::AccessibilityNode;
use tabref_core::contract::Hit;

use super::id::hash;
use super::model::ModelBuilder;
use crate::outline::outline_builder::{Loaders, OutlineBuilder};
use crate::{DomTree, OutlineInput, TextMatch, squash, subtree_text};

#[path = "search_ax_line.rs"]
mod ax_line;
use ax_line::{AxMatch, ax_matches, nearest_ref, source_text};

pub(super) fn hits(
    input: &OutlineInput,
    (loaders, tokens): (
        &Loaders,
        &mut HashMap<tabref_core::contract::NodeId, crate::ElementToken>,
    ),
    ax: &AccessibilityNode,
    text: &str,
    (role, include_ax_control): (Option<&str>, bool),
) -> Vec<Hit> {
    let outline = OutlineBuilder::new(input, true, Some(loaders));
    let origins: HashMap<_, _> = outline
        .captures
        .iter()
        .flat_map(|trees| trees.iter())
        .flat_map(|tree| {
            tree.nodes.iter().filter_map(|node| {
                let key = (tree.target_id.clone(), node.backend_id);
                input
                    .refs
                    .contains_key(&key)
                    .then(|| outline.token(tree, node.backend_id))
                    .flatten()
                    .map(|token| (key, token))
            })
        })
        .collect();
    let mut model = ModelBuilder { input, tokens };
    let tab = input
        .trees
        .first()
        .map_or("", |tree| tree.target_id.as_str());
    let matches = match role {
        None => merged_matches(input, ax, text),
        Some(role) => ax_matches(input, ax, text, Some(&normalize_role(role)))
            .into_iter()
            .map(|hit| hit.fallback_with_control(include_ax_control.then_some(input)))
            .collect(),
    };
    matches
        .into_iter()
        .enumerate()
        .map(|(index, hit)| Hit {
            hits: hit.hits,
            section: hit.section,
            line: hit.line,
            control: hit.control.map(|control| {
                model.search_control(
                    control,
                    &origins,
                    hash(&format!("{tab}:search:{text}:{index}:control")),
                )
            }),
            hidden: hit.hidden,
            expander: hit.expander.map(|control| {
                model.search_control(
                    control,
                    &origins,
                    hash(&format!("{tab}:search:{text}:{index}:expander")),
                )
            }),
        })
        .collect()
}

type Key = (String, i64);

fn normalize_role(role: &str) -> String {
    let role = role.trim().to_ascii_lowercase();
    match role.as_str() {
        "textbox" | "textarea" | "searchbox" | "input" => "textfield",
        "radio" => "radiobutton",
        "select" => "combobox",
        "img" => "image",
        "text" => "statictext",
        "spinbutton" => "incrementor",
        "gridcell" => "cell",
        _ => return role,
    }
    .into()
}

fn merged_matches(input: &OutlineInput, ax: &AccessibilityNode, text: &str) -> Vec<TextMatch> {
    let trees: Vec<_> = input
        .trees
        .iter()
        .chain(input.frames.values().flatten())
        .collect();
    let mut covered: HashMap<&str, HashSet<i64>> = HashMap::new();
    let mut sources = HashSet::new();
    let mut nearest = HashMap::new();
    let folded = squash(text).to_lowercase();
    let mut ax_text = None;
    let unique = |query: &str, raw: &str, reference: Option<&str>| {
        let query = query.to_lowercase();
        let raw = raw.to_lowercase();
        !ax_text
            .get_or_insert_with(|| all_ax_text(input, ax))
            .iter()
            .any(|(owner, text)| {
                text.contains(&query)
                    && !(*owner == reference && {
                        let text = squash(text);
                        text == query || text == raw
                    })
            })
    };
    let (dom, total) = TextMatch::search_located(
        input,
        text,
        usize::MAX,
        |tree, index, source| {
            let source = source.to_lowercase();
            if folded.is_empty() || !source.contains(&folded) {
                return;
            }
            let backend = tree.nodes[index].backend_id;
            covered
                .entry(tree.target_id.as_str())
                .or_default()
                .insert(backend);
            let reference = nearest
                .entry((tree.target_id.as_str(), backend))
                .or_insert_with(|| {
                    tree.ancestors(index).into_iter().find_map(|index| {
                        input
                            .refs
                            .get(&(tree.target_id.clone(), tree.nodes[index].backend_id))
                            .map(|label| label.ref_text.as_str())
                    })
                });
            sources.insert((*reference, source));
        },
        unique,
    );
    let ax = ax_matches(input, ax, text, None);
    if total == 0 {
        return ax.into_iter().map(AxMatch::fallback).collect();
    }
    let positions = positions(&trees);
    let reverse: HashMap<_, _> = input
        .refs
        .iter()
        .map(|(key, label)| (label.ref_text.as_str(), key))
        .collect();
    expand_coverage(&trees, &mut covered);
    let mut ordered: Vec<_> = dom
        .into_iter()
        .map(|(target, backend, hit)| {
            (
                positions
                    .get(&(target, backend))
                    .copied()
                    .unwrap_or(usize::MAX),
                hit,
            )
        })
        .collect();
    let mut sections = None;
    for hit in ax {
        let key = hit
            .reference
            .and_then(|reference| reverse.get(reference).copied());
        if key.is_some_and(|(target, backend)| {
            covered
                .get(target.as_str())
                .is_some_and(|nodes| nodes.contains(backend))
        }) || hit
            .sources
            .iter()
            .all(|source| sources.contains(&(hit.reference, squash(source).to_lowercase())))
        {
            continue;
        }
        let position = key.and_then(|key| positions.get(key)).copied();
        let section = position.map_or_else(Vec::new, |position| {
            let sections = sections.get_or_insert_with(|| section_paths(&trees));
            let n = sections.partition_point(|(start, _)| *start <= position);
            sections[..n]
                .last()
                .map_or_else(Vec::new, |(_, path)| path.clone())
        });
        ordered.push((
            position.unwrap_or(usize::MAX),
            hit.text_match(input, section),
        ));
    }
    ordered.sort_by_key(|(position, _)| *position);
    ordered.into_iter().map(|(_, hit)| hit).collect()
}

fn all_ax_text<'a>(
    input: &OutlineInput,
    root: &'a AccessibilityNode,
) -> Vec<(Option<&'a str>, String)> {
    let mut texts = Vec::new();
    let mut pending = vec![(root, None)];
    while let Some((node, owner)) = pending.pop() {
        let owner = nearest_ref(input, node).or(owner);
        texts.extend(source_text(node).map(|text| (owner, text.to_lowercase())));
        pending.extend(node.children.iter().map(|child| (child, owner)));
    }
    texts
}

fn positions(trees: &[&DomTree]) -> HashMap<Key, usize> {
    trees
        .iter()
        .flat_map(|tree| {
            tree.nodes
                .iter()
                .map(|node| (tree.target_id.clone(), node.backend_id))
        })
        .enumerate()
        .map(|(index, key)| (key, index))
        .collect()
}

fn section_paths(trees: &[&DomTree]) -> Vec<(usize, Vec<String>)> {
    let mut sections = Vec::new();
    let mut offset = 0;
    for tree in trees {
        let mut path: Vec<(u8, String)> = Vec::new();
        sections.push((offset, Vec::new()));
        for (index, node) in tree.nodes.iter().enumerate() {
            if let Some(level) = node
                .tag()
                .strip_prefix('H')
                .and_then(|level| level.parse().ok())
                .filter(|level| (1..=6).contains(level))
            {
                path.retain(|(known, _)| *known < level);
                path.push((level, subtree_text(tree, index)));
                sections.push((
                    offset + index + 1,
                    path.iter().map(|(_, text)| text.clone()).collect(),
                ));
            }
        }
        offset += tree.nodes.len();
    }
    sections
}

fn expand_coverage(trees: &[&DomTree], covered: &mut HashMap<&str, HashSet<i64>>) {
    for tree in trees {
        let Some(covered) = covered.get_mut(tree.target_id.as_str()) else {
            continue;
        };
        let mut inside = vec![false; tree.nodes.len()];
        let mut labels = HashSet::new();
        let mut ids = HashSet::new();
        for (index, node) in tree.nodes.iter().enumerate() {
            inside[index] = covered.contains(&node.backend_id)
                || node.parent.is_some_and(|parent| inside[parent]);
            if inside[index] {
                labels.extend(node.attr("for"));
                ids.extend(node.attr("id"));
            }
        }
        for (index, node) in tree.nodes.iter().enumerate() {
            if inside[index]
                || node.attr("id").is_some_and(|id| labels.contains(id))
                || node
                    .attr("aria-labelledby")
                    .is_some_and(|names| names.split_whitespace().any(|id| ids.contains(id)))
            {
                covered.insert(node.backend_id);
            }
        }
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
