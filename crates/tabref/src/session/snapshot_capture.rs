use std::sync::Arc;

use tabref_core::{AppError, new_snapshot_id};
use tabref_page::{PageInfo, snapshot_page_within_budget};

use super::Session;
use super::captured_snapshot::{CapturedSnapshot, SnapshotOrigin};

impl Session {
    /// Reads the current tab, gives every actionable node a ref (keeping
    /// the number an element had in the tab's earlier snapshots) and saves
    /// the refs as a new snapshot. Slow iframes are left out rather than costing
    /// the page. A daemon command that keeps captures arms the page's watch
    /// first and keeps this one.
    pub(crate) fn capture(&mut self) -> Result<CapturedSnapshot, AppError> {
        self.shared_capture().map(Arc::unwrap_or_clone)
    }

    /// [`Session::capture`], shared with the daemon's kept capture rather
    /// than copied.
    pub(crate) fn shared_capture(&mut self) -> Result<Arc<CapturedSnapshot>, AppError> {
        let page = self.page()?;
        let deadline = self.deadline();
        let watch = self.arm_watch(&page);
        let snapshot = snapshot_page_within_budget(self.connection(), &page, deadline)?;
        let info = PageInfo::read(self.connection(), &page.target_id, deadline)?;
        let snapshot_id = new_snapshot_id();
        let mut map = self.continued_refs(&page.target_id, &info.url);
        let mut tree = snapshot.tree;
        let ref_count = self.number_refs(&mut tree, &snapshot_id, &mut map)?;
        self.store().save(&snapshot_id, &map)?;
        self.remember_latest(&page.target_id, &snapshot_id)?;
        let captured = Arc::new(CapturedSnapshot {
            snapshot_id,
            tree,
            info,
            origin: snapshot.main_frame.map(|frame| SnapshotOrigin {
                target_id: page.target_id.clone(),
                frame_id: frame.frame_id,
                loader_id: frame.loader_id,
                url: frame.url,
            }),
            ref_count,
            unreadable_frames: snapshot.unreadable_frames.len(),
            skipped_frames: snapshot.skipped_frames,
            dom_captures: snapshot
                .dom_captures
                .into_iter()
                .map(|(target, reply)| (target, reply.into()))
                .collect(),
        });
        self.keep(&page, &captured, watch);
        Ok(captured)
    }
}
