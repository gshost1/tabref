use serde_json::Value;

use super::cdp_event::CdpEvent;

struct Child {
    session: String,
    attachment: CdpEvent,
    ready: bool,
}

pub(super) struct BindingSessions {
    root: String,
    world: String,
    children: Vec<Child>,
}

impl BindingSessions {
    pub(super) fn new(root: &str, world: &str) -> Self {
        Self {
            root: root.to_owned(),
            world: world.to_owned(),
            children: Vec::new(),
        }
    }

    pub(super) fn contains(&self, session: &str) -> bool {
        session == self.root || self.children.iter().any(|child| child.session == session)
    }

    pub(super) fn children<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = CdpEvent> + 'a {
        self.children
            .iter()
            .filter(move |child| {
                child.ready && child.attachment.session_id.as_deref() == Some(parent)
            })
            .map(|child| child.attachment.clone())
    }

    pub(super) fn attachments(&self) -> impl Iterator<Item = (&CdpEvent, bool)> {
        self.children
            .iter()
            .map(|child| (&child.attachment, child.ready))
    }

    pub(super) fn ready(&mut self, session: &str) {
        if let Some(child) = self
            .children
            .iter_mut()
            .find(|child| child.session == session)
        {
            child.ready = true;
            child.attachment.params["waitingForDebugger"] = Value::Bool(false);
        }
    }

    pub(super) fn observe(&mut self, event: &CdpEvent) -> bool {
        if event.method == "Target.detachedFromTarget" {
            let Some(detached) = event.params["sessionId"].as_str() else {
                return false;
            };
            if self.contains(detached) {
                self.children.retain(|child| child.session != detached);
                return true;
            }
        }
        if !event
            .session_id
            .as_deref()
            .is_some_and(|session| self.contains(session))
        {
            return false;
        }
        match event.method.as_str() {
            "Target.attachedToTarget"
                if event
                    .params
                    .pointer("/targetInfo/type")
                    .and_then(Value::as_str)
                    == Some("iframe") =>
            {
                if let Some(session) = event.params["sessionId"].as_str() {
                    self.children.push(Child {
                        session: session.to_owned(),
                        attachment: event.clone(),
                        ready: false,
                    });
                    return true;
                }
                false
            }
            "Runtime.executionContextCreated" => {
                event
                    .params
                    .pointer("/context/name")
                    .and_then(Value::as_str)
                    == Some(&self.world)
            }
            "Runtime.executionContextDestroyed"
            | "Runtime.executionContextsCleared"
            | "Page.frameDetached"
            | "DOM.documentUpdated"
            | "DOM.bindingInvalidated"
            | "DOM.unreadable"
            | "DOM.shadowRootPushed"
            | "DOM.shadowRootPopped" => true,
            _ => false,
        }
    }
}
