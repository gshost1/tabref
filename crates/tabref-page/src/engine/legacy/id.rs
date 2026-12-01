use tabref_core::contract::NodeId;

use crate::ElementToken;

/// The LegacyEngine control ID for a 0.2 element token.
pub fn control_id(token: &ElementToken) -> NodeId {
    element_id(token, "control")
}

pub(super) fn element_id(token: &ElementToken, kind: &str) -> NodeId {
    hash(&format!("{token}:{kind}"))
}

pub(super) fn child_id(parent: NodeId, kind: &str, index: usize) -> NodeId {
    hash(&format!("{}:{kind}:{index}", parent.0))
}

pub(super) fn hash(identity: &str) -> NodeId {
    NodeId(identity.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    }))
}

#[cfg(test)]
mod tests {
    use tabref_core::contract::NodeId;

    use super::{child_id, element_id, hash};
    use crate::ElementToken;

    #[test]
    fn uses_stable_fnv1a() {
        assert_eq!(hash("hello"), NodeId(0xa430d84680aabd0b));
        let first = ElementToken::parse("cdp:tab:frame:loader1:23").unwrap();
        let second = ElementToken::parse("cdp:tab:frame:loader1:23").unwrap();
        let navigated = ElementToken::parse("cdp:tab:frame:loader2:23").unwrap();
        let control = element_id(&first, "control");
        assert_eq!(control, element_id(&second, "control"));
        assert_ne!(control, element_id(&navigated, "control"));
        assert_ne!(control, element_id(&first, "block"));
    }

    #[test]
    fn item_identity_includes_kind_and_parent_position() {
        let parent = NodeId(12);
        assert_ne!(child_id(parent, "text", 1), child_id(parent, "break", 1));
        assert_ne!(child_id(parent, "text", 1), child_id(parent, "text", 2));
        assert_ne!(child_id(parent, "text", 1), child_id(NodeId(13), "text", 1));
    }
}
