#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EngineKind {
    Legacy,
    Mirror,
}

pub(crate) fn requested() -> EngineKind {
    parse(std::env::var("TABREF_ENGINE").ok().as_deref())
}

fn parse(value: Option<&str>) -> EngineKind {
    match value {
        Some("mirror") => EngineKind::Mirror,
        _ => EngineKind::Legacy,
    }
}

pub(crate) fn running() -> EngineKind {
    available(requested())
}

fn available(requested: EngineKind) -> EngineKind {
    match requested {
        EngineKind::Legacy | EngineKind::Mirror => EngineKind::Legacy,
    }
}

pub(crate) fn name(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Legacy => "legacy",
        EngineKind::Mirror => "mirror",
    }
}

#[cfg(test)]
mod tests {
    use super::{EngineKind, available, name, parse, running};

    #[test]
    fn only_mirror_selects_the_mirror_request() {
        assert_eq!(parse(Some("mirror")), EngineKind::Mirror);
        for value in [
            None,
            Some("legacy"),
            Some(""),
            Some("Mirror"),
            Some("other"),
        ] {
            assert_eq!(parse(value), EngineKind::Legacy);
        }
    }

    #[test]
    fn only_legacy_is_available() {
        assert_eq!(available(EngineKind::Legacy), EngineKind::Legacy);
        assert_eq!(available(EngineKind::Mirror), EngineKind::Legacy);
        assert_eq!(running(), EngineKind::Legacy);
    }

    #[test]
    fn status_uses_the_wire_names() {
        assert_eq!(name(EngineKind::Legacy), "legacy");
        assert_eq!(name(EngineKind::Mirror), "mirror");
    }
}
