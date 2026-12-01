use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::Value;
use tabref_core::AppError;

#[derive(Default)]
pub(super) struct Pierced {
    pub(super) open: Vec<i64>,
    pub(super) closed: Vec<i64>,
    pub(super) incomplete: bool,
    pub(super) truncated: bool,
}

#[derive(Clone, Copy)]
enum Object {
    Envelope,
    Result,
    Node(usize),
}

#[derive(Clone, Copy)]
enum Scope {
    Object(Object),
    List { host: usize, shadow: bool },
}

#[derive(Default)]
struct Node {
    parent: Option<usize>,
    shadow: bool,
    backend: Option<i64>,
    kind: Option<String>,
    node_type: Option<u8>,
    visible: bool,
    child_count: usize,
    children_seen: usize,
    foreign: bool,
}

#[derive(Default)]
struct Scan {
    nodes: Vec<Node>,
    stack: Vec<(Scope, bool)>,
}

pub(super) fn pierced_reply(reply: Value, document: bool) -> Result<Pierced, AppError> {
    reply
        .as_str()
        .and_then(|text| Scan::read(text, document))
        .ok_or_else(|| AppError::internal("Unreadable pierced DOM reply"))
}

impl Scan {
    fn read(mut text: &str, document: bool) -> Option<Pierced> {
        let mut scan = Self::default();
        scan.enter_object(&mut text, Object::Envelope)?;
        while let Some((scope, first)) = scan.stack.pop() {
            let close = match scope {
                Scope::Object(_) => '}',
                Scope::List { .. } => ']',
            };
            if take(&mut text, close) {
                continue;
            }
            if !first && !take(&mut text, ',') {
                return None;
            }
            scan.stack.push((scope, false));
            match scope {
                Scope::Object(object) => {
                    let key: String = read(&mut text)?;
                    if !take(&mut text, ':') {
                        return None;
                    }
                    scan.field(&mut text, object, &key, document)?;
                }
                Scope::List { host, shadow } => {
                    if !shadow {
                        scan.nodes[host].children_seen += 1;
                    }
                    scan.enter_node(&mut text, Some(host), shadow)?;
                }
            }
        }
        if !text.trim().is_empty()
            || scan.nodes.is_empty()
            || (document && scan.nodes[0].node_type != Some(9))
        {
            return None;
        }
        Some(scan.hosts())
    }

    fn enter_object(&mut self, text: &mut &str, object: Object) -> Option<()> {
        if !take(text, '{') {
            return None;
        }
        self.stack.push((Scope::Object(object), true));
        Some(())
    }

    fn enter_node(&mut self, text: &mut &str, parent: Option<usize>, shadow: bool) -> Option<()> {
        let index = self.nodes.len();
        self.nodes.push(Node {
            parent,
            shadow,
            foreign: parent.is_some_and(|parent| self.nodes[parent].foreign),
            ..Node::default()
        });
        self.enter_object(text, Object::Node(index))
    }

    fn field(&mut self, text: &mut &str, object: Object, key: &str, document: bool) -> Option<()> {
        match (object, key) {
            (Object::Envelope, "result") => self.enter_object(text, Object::Result)?,
            (Object::Result, "root" | "node")
                if key == if document { "root" } else { "node" } && self.nodes.is_empty() =>
            {
                self.enter_node(text, None, false)?;
            }
            (Object::Node(host), "children" | "shadowRoots") => {
                if !take(text, '[') {
                    return None;
                }
                self.stack.push((
                    Scope::List {
                        host,
                        shadow: key == "shadowRoots",
                    },
                    true,
                ));
            }
            (Object::Node(host), "contentDocument") => {
                let index = self.nodes.len();
                self.enter_node(text, Some(host), false)?;
                self.nodes[index].foreign |= !document;
            }
            (Object::Node(index), "backendNodeId") => self.nodes[index].backend = Some(read(text)?),
            (Object::Node(index), "nodeType") => self.nodes[index].node_type = Some(read(text)?),
            (Object::Node(index), "childNodeCount") => self.nodes[index].child_count = read(text)?,
            (Object::Node(index), "shadowRootType") => self.nodes[index].kind = Some(read(text)?),
            _ => {
                read::<IgnoredAny>(text)?;
            }
        }
        Some(())
    }

    fn hosts(&mut self) -> Pierced {
        let mut hosts = Pierced::default();
        for index in 0..self.nodes.len() {
            let node = &self.nodes[index];
            let parent = node.parent.map(|parent| &self.nodes[parent]);
            let visible = parent.is_none_or(|parent| parent.visible);
            if visible
                && (!node.shadow || node.kind.as_deref() == Some("open"))
                && node.child_count > node.children_seen
            {
                hosts.truncated = true;
            }
            if !visible || !node.shadow {
                self.nodes[index].visible = visible;
                continue;
            }
            if node.foreign {
                self.nodes[index].visible = node.kind.as_deref() == Some("open");
                continue;
            }
            let backend = parent.and_then(|host| host.backend);
            match (node.kind.as_deref(), backend) {
                (Some("open"), Some(backend)) => {
                    hosts.open.push(backend);
                    self.nodes[index].visible = true;
                }
                (Some("closed"), Some(backend)) => hosts.closed.push(backend),
                (Some("user-agent"), _) => {}
                _ => hosts.incomplete = true,
            }
        }
        hosts
    }
}

fn take(text: &mut &str, prefix: char) -> bool {
    *text = text.trim_start();
    if let Some(rest) = text.strip_prefix(prefix) {
        *text = rest;
        true
    } else {
        false
    }
}

fn read<T: DeserializeOwned>(text: &mut &str) -> Option<T> {
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<T>();
    let value = stream.next()?.ok()?;
    *text = &text[stream.byte_offset()..];
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_deep_pierced_nodes_even_when_host_fields_follow_children() {
        let mut body = String::from(r#"{"id":1,"result":{"root":{"nodeType":9,"children":["#);
        body.push_str(&r#"{"children":["#.repeat(300));
        body.push_str(r#"{"shadowRoots":[{"shadowRootType":"open","children":[{"backendNodeId":10,"shadowRoots":[{"shadowRootType":"closed","children":[{"backendNodeId":999,"shadowRoots":[{"shadowRootType":"open"}]}]}]}]}],"backendNodeId":9}"#);
        body.push_str(&"]}".repeat(300));
        body.push_str("]}}}");
        let result = pierced_reply(Value::String(body), true).unwrap();
        assert_eq!(result.open, [9]);
        assert_eq!(result.closed, [10]);
        assert!(!result.incomplete);
    }

    #[test]
    fn rejects_incomplete_json_or_a_missing_document_root() {
        for text in [
            r#"{"result":{"root":{"nodeType":9}}"#,
            r#"{"result":{"root":{"nodeType":1}}}"#,
        ] {
            assert!(pierced_reply(Value::String(text.into()), true).is_err());
        }
    }

    #[test]
    fn reports_unreturned_children_in_open_trees_but_not_closed_roots() {
        let reply = |kind| {
            Value::String(format!(
                r#"{{"result":{{"node":{{"backendNodeId":9,
                "childNodeCount":1,"children":[{{"nodeType":3}}],
                "shadowRoots":[{{"shadowRootType":"{kind}","childNodeCount":1}}]}}}}}}"#
            ))
        };
        assert!(pierced_reply(reply("open"), false).unwrap().truncated);
        assert!(!pierced_reply(reply("closed"), false).unwrap().truncated);
    }
}
