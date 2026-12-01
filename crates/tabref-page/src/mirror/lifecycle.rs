use serde_json::json;
use tabref_cdp::{CdpConnection, CdpEvent, PageSession, is_target_gone};
use tabref_core::{AppError, Deadline};

use super::{FrameWorld, Mirror, MirrorEvent, MirrorEventKind};

impl Mirror {
    pub(super) fn on_lifecycle(
        &mut self,
        conn: &mut CdpConnection,
        event: CdpEvent,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let session = event.session_id.as_deref().unwrap_or_default();
        match event.method.as_str() {
            "Target.attachedToTarget" => self.install_child(conn, &event, deadline)?,
            "DOM.documentUpdated" | "DOM.bindingInvalidated" => {
                let reason = match event.method.as_str() {
                    "DOM.documentUpdated" => "shadow_document_updated",
                    _ => "shadow_binding_invalidated",
                };
                self.invalidate_shadow_tracking(session, reason);
            }
            "DOM.unreadable" => self.retrack_after_unreadable_dom_event(session),
            "DOM.shadowRootPushed" | "DOM.shadowRootPopped" => {
                self.on_shadow(conn, session, &event, deadline);
            }
            _ => self.update_worlds(&event),
        }
        Ok(())
    }

    pub(super) fn update_worlds(&mut self, event: &CdpEvent) {
        let session = event.session_id.as_deref().unwrap_or_default();
        match event.method.as_str() {
            "Target.detachedFromTarget" => {
                if let Some(detached) = event.params["sessionId"].as_str() {
                    self.injection.scripts.remove(detached);
                    self.clear_shadow_tracking(detached);
                    self.drop_session(detached);
                    let frames: Vec<_> = self
                        .seen_worlds
                        .values()
                        .filter(|world| world.session_id == detached)
                        .map(|world| world.frame_id.clone())
                        .collect();
                    for frame in frames {
                        self.frame_gone(&frame);
                    }
                }
            }
            "Runtime.executionContextCreated" => {
                let context = &event.params["context"];
                if let (Some(frame_id), Some(context_id)) = (
                    context
                        .pointer("/auxData/frameId")
                        .and_then(serde_json::Value::as_str),
                    context["id"].as_u64(),
                ) {
                    if let Some(old) = self.seen_worlds.get(frame_id)
                        && (old.context_id != context_id || old.session_id != session)
                    {
                        let old = old.clone();
                        self.drop_context(&old.session_id, old.context_id);
                        self.reset_frame_document(&old.session_id, frame_id);
                    }
                    self.contexts
                        .insert((session.to_owned(), context_id), frame_id.to_owned());
                    let world = FrameWorld {
                        session_id: session.to_owned(),
                        frame_id: frame_id.to_owned(),
                        context_id,
                    };
                    self.seen_worlds.insert(frame_id.to_owned(), world.clone());
                    self.frames.insert(frame_id.to_owned(), world);
                }
            }
            "Runtime.executionContextDestroyed" => {
                if let Some(id) = event.params["executionContextId"].as_u64() {
                    self.drop_context(session, id);
                }
            }
            "Runtime.executionContextsCleared" => self.drop_session(session),
            "Page.frameDetached" if event.params["reason"] == "remove" => {
                if let Some(frame) = event.params["frameId"].as_str() {
                    self.frame_gone(frame);
                }
            }
            _ => {}
        }
    }

    fn install_child(
        &mut self,
        conn: &mut CdpConnection,
        event: &CdpEvent,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let (Some(session), Some(target)) = (
            event.params["sessionId"].as_str(),
            event
                .params
                .pointer("/targetInfo/targetId")
                .and_then(serde_json::Value::as_str),
        ) else {
            return Ok(());
        };
        if conn.is_session_detached(session) {
            return Ok(());
        }
        let configured = self.injection.configure(conn, session, deadline);
        let resume = if event.params["waitingForDebugger"] == true {
            let resume_by = if configured.is_err() {
                Deadline::after(250).unwrap_or(deadline)
            } else {
                deadline
            };
            conn.call(
                "Runtime.runIfWaitingForDebugger",
                json!({}),
                Some(session),
                resume_by,
            )
            .map(|_| ())
        } else {
            Ok(())
        };
        let result = configured.and(resume).and_then(|()| {
            self.injection.ensure_existing(
                conn,
                &PageSession {
                    target_id: target.to_owned(),
                    session_id: session.to_owned(),
                },
                deadline,
            )
        });
        match result {
            Ok(()) => {
                self.shadow_retrack.insert(session.to_owned());
                conn.ready_binding_child(self.binding_name(), session);
            }
            Err(error) => {
                let resync = self
                    .sequences
                    .entry(target.to_owned())
                    .or_default()
                    .resync("child_install_failed");
                self.enqueue(MirrorEvent {
                    session_id: session.to_owned(),
                    frame_id: target.to_owned(),
                    kind: MirrorEventKind::Resync(resync),
                });
                if !is_target_gone(&error) {
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}
