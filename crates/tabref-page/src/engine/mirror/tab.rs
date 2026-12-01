use std::collections::{BTreeMap, HashMap, HashSet};

use tabref_cdp::{CdpConnection, PageSession, list_frames};
use tabref_core::{
    AppError, Deadline,
    contract::{BlockKind, Coverage, Frames, Item, PageModel, TabId, TruncatedFrame, Truncation},
};

use crate::mirror::{FrameWorld, Mirror};
use crate::outline::frame_walk::{FORM_ROLES, LARGE_FRAME_SHARE};
use crate::outline::url_resolve::origin_of;

use super::{
    MirrorModelStore,
    ax::AxCache,
    delivery::with_failed_frame,
    live::{Frame, Tab, count, graft, read_facts},
    processing::MAX_SEED_ATTEMPTS,
    project::{Input, Projection, RefEntry, empty_block},
    replay::{FrameDom, Impact},
};

impl Tab {
    pub(super) fn seed(
        &mut self,
        (conn, page, mirror): (&mut CdpConnection, &PageSession, &mut Mirror),
        world: Option<FrameWorld>,
        ids: &mut MirrorModelStore,
        (budget, deadline): (usize, Deadline),
    ) -> Result<(), AppError> {
        let Some(world) = world else { return Ok(()) };
        let dump = mirror
            .dump(conn, &world.frame_id, Some(budget), deadline)
            .map_err(|error| with_failed_frame(error, &world.frame_id))?;
        let dom = FrameDom::new(dump);
        let navigation = world.frame_id == page.target_id && dom.doc != self.document;
        let replacement = self
            .frames
            .get(&world.frame_id)
            .is_none_or(|frame| frame.dom.doc != dom.doc);
        let ax = if replacement {
            AxCache::load(conn, mirror, &world, &dom, deadline)?
        } else {
            let old = self
                .frames
                .get(&world.frame_id)
                .ok_or_else(|| AppError::internal("Missing mirror frame"))?;
            let mut ax = old.ax.clone();
            let impact = Impact {
                touched: dom.nodes.keys().copied().collect(),
                removed: old
                    .dom
                    .nodes
                    .keys()
                    .filter(|id| !dom.nodes.contains_key(id))
                    .copied()
                    .collect(),
                ..Impact::default()
            };
            ax.refresh((conn, &world), &dom, &impact, deadline)?;
            ax
        };
        let parents = list_frames(conn, page, deadline)?;
        let mut owner = None;
        if world.frame_id != page.target_id {
            let listed = parents
                .iter()
                .find(|entry| entry.frame_id == world.frame_id)
                .and_then(|entry| entry.parent_id.as_deref());
            let candidates = listed.into_iter().chain(
                mirror
                    .frames()
                    .filter(|candidate| candidate.frame_id != world.frame_id)
                    .map(|candidate| candidate.frame_id.as_str()),
            );
            for parent in candidates {
                if let Ok(Some(id)) = mirror.frame_owner(conn, parent, &world.frame_id, deadline) {
                    owner = Some((parent.to_owned(), id));
                    break;
                }
            }
        }
        let facts = read_facts(conn, mirror, &world, dom.nodes.keys().copied(), deadline)?;
        if navigation {
            for frame in self.frames.keys() {
                ids.forget_frame(&page.target_id, frame);
            }
            self.frames.clear();
            self.document.clone_from(&dom.doc);
            self.roots = None;
        }
        ids.set_frame_document(&page.target_id, &world.frame_id, &dom.doc);
        let projection =
            if let Some(old) = self.frames.remove(&world.frame_id).filter(|_| !replacement) {
                let mut projection = old.projection;
                projection.invalidate(
                    &Input {
                        tab: &page.target_id,
                        frame: &world.frame_id,
                        dom: &dom,
                        facts: &facts,
                        ax: &ax,
                    },
                    &Impact {
                        touched: dom.nodes.keys().copied().collect(),
                        removed: old
                            .dom
                            .nodes
                            .keys()
                            .filter(|id| !dom.nodes.contains_key(id))
                            .copied()
                            .collect(),
                        ..Impact::default()
                    },
                    &[],
                    ids,
                );
                projection
            } else {
                Projection::default()
            };
        self.frames.insert(
            world.frame_id.clone(),
            Frame {
                world,
                dom,
                ax,
                projection,
                facts,
                rows: HashMap::new(),
                owner,
                shadow_gap: false,
                environment: None,
            },
        );
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        tab: &TabId,
        ids: &mut MirrorModelStore,
        recording: &super::recording::Recording,
        uncovered: u32,
    ) -> Result<(), AppError> {
        let Some(frame) = self.frames.get(tab) else {
            return Ok(());
        };
        let url = frame.dom.url.clone();
        let [width, height] = frame
            .environment
            .as_ref()
            .map_or([0.0; 2], |env| env.viewport);
        let viewport_area = width * height;
        let (body, dialogs) = match self.roots {
            Some(pair) => pair,
            None => {
                let pair = (ids.allocate_id(tab)?, ids.allocate_id(tab)?);
                self.roots = Some(pair);
                pair
            }
        };
        let mut model = PageModel {
            tab: tab.clone(),
            version: ids.first_version(),
            url: url.clone(),
            title: frame.dom.title.clone(),
            body: empty_block(body, BlockKind::Generic),
            dialogs: empty_block(dialogs, BlockKind::Dialogs),
            ref_order: vec![],
            frames: Frames::default(),
            truncated: None,
        };
        let mut fragments = BTreeMap::new();
        let mut refs = HashMap::new();
        let mut cuts = Vec::new();
        let mut owners = Vec::new();
        for (key, frame) in &mut self.frames {
            let input = Input {
                tab,
                frame: key,
                dom: &frame.dom,
                facts: &frame.facts,
                ax: &frame.ax,
            };
            fragments.insert(key.clone(), frame.projection.project(&input, ids)?);
            refs.insert(key.clone(), frame.projection.refs(&input, ids)?);
            if frame.dom.nodes_left != 0 {
                cuts.push(TruncatedFrame {
                    frame: key.clone(),
                    nodes_left: count(frame.dom.nodes_left),
                });
            }
            if let Some(owner) = &frame.owner {
                owners.push((key.clone(), owner.clone()));
            }
        }
        let ref_mounts = owners
            .iter()
            .map(|(child, owner)| (owner.clone(), child.clone()))
            .collect();
        graft_refs(tab, &ref_mounts, &mut refs, &mut model.ref_order);
        let mut excluded = HashSet::new();
        let mounts: HashMap<_, _> = owners
            .into_iter()
            .filter_map(|(child, (parent, node))| {
                let parent = self.frames.get(&parent)?;
                let frame = self.frames.get(&child)?;
                let block = parent.projection.block_id(node)?;
                let rect = &parent.facts.get(&node)?.rect;
                let cross = parent.world.session_id != frame.world.session_id
                    || origin_of(&frame.dom.url)
                        .is_some_and(|origin| Some(origin) != origin_of(&url));
                let large = viewport_area > 0.0
                    && rect.width * rect.height >= viewport_area * LARGE_FRAME_SHARE;
                if cross && !large && !holds_frame_input(&fragments.get(&child)?.items) {
                    model.frames.stats.cross_origin += 1;
                    fragments.remove(&child);
                    excluded.insert(block);
                    return None;
                }
                let label = origin_of(&frame.dom.url)
                    .and_then(|origin| origin.split_once("://"))
                    .map(|(_, host)| host.to_owned());
                Some((block, (child, label)))
            })
            .collect();
        if let Some(main) = fragments.remove(tab) {
            model.body.items = main.items;
            model.dialogs.items = main.dialogs;
        }
        while let [Item::Block(block)] = model.body.items.as_mut_slice() {
            if block.kind != BlockKind::Generic || block.label.is_some() {
                break;
            }
            model.body.items = std::mem::take(&mut block.items);
        }
        super::block_kind::trim_runs(&mut model.body.items);
        graft(
            &mut model.body.items,
            &mut model.dialogs.items,
            (&mounts, &excluded),
            &mut fragments,
            &mut model.frames.stats.shown,
        );
        model.frames.stats.unread = unread_frames(tab, fragments.len(), &self.seed_failures);
        self.project_rows(&mut model);
        let coverage = Coverage {
            unread_frames: count(model.frames.stats.unread),
            unchecked_elements: self.frames.values().fold(
                uncovered.saturating_add(count(cuts.len())),
                |gaps, frame| {
                    gaps.saturating_add(count(frame.dom.opaque.len()))
                        .saturating_add(u32::from(frame.shadow_gap))
                },
            ),
        };
        model.truncated = (!cuts.is_empty()).then_some(Truncation { frames: cuts });
        let first = self.history.current().is_none();
        let step = self.history.publish(&self.document, model, coverage);
        if (first || step.is_some())
            && let Some(model) = self.history.current()
        {
            recording.model(model, step.as_ref())?;
        }
        Ok(())
    }
}

type FrameRefs = HashMap<String, Vec<RefEntry>>;

fn unread_frames(
    tab: &TabId,
    unmounted: usize,
    failures: &HashMap<String, (FrameWorld, u8)>,
) -> usize {
    unmounted.saturating_add(
        failures
            .iter()
            .filter(|(frame, (_, attempts))| *frame != tab && *attempts == MAX_SEED_ATTEMPTS)
            .count(),
    )
}

fn holds_frame_input(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Control(control) => FORM_ROLES.contains(&control.role.as_str()),
        Item::Block(block) => holds_frame_input(&block.items),
        _ => false,
    })
}

fn graft_refs(
    frame: &str,
    mounts: &HashMap<(String, crate::mirror::NodeId), String>,
    refs: &mut FrameRefs,
    out: &mut Vec<tabref_core::contract::RefNode>,
) {
    for (dom, node) in refs.remove(frame).into_iter().flatten() {
        out.extend(node);
        if let Some(child) = mounts.get(&(frame.to_owned(), dom)) {
            graft_refs(child, mounts, refs, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_subframes_stay_unread_until_the_failure_is_cleared() {
        let tab = "top".to_owned();
        let entry = |frame: &str, attempts| {
            (
                frame.to_owned(),
                (
                    FrameWorld {
                        frame_id: frame.to_owned(),
                        session_id: "session".into(),
                        context_id: 1,
                    },
                    attempts,
                ),
            )
        };
        let mut failures = HashMap::from([
            entry("top", MAX_SEED_ATTEMPTS),
            entry("dropped", MAX_SEED_ATTEMPTS),
            entry("retrying", MAX_SEED_ATTEMPTS - 1),
        ]);
        assert_eq!(unread_frames(&tab, 0, &failures), 1);
        assert_eq!(unread_frames(&tab, 2, &failures), 3);
        failures.remove("dropped");
        assert_eq!(unread_frames(&tab, 0, &failures), 0);
    }
}
