use std::collections::BTreeMap;

use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tabref_core::contract::NodeId;

use super::Cursor;
use crate::view::v03::reply::{CutRegion, Shown};

const ALL: &str = "tabref see --all";
const FIND: &str = "tabref see --find <text>";
const ROWS: &str = "tabref see --rows ";

#[derive(Serialize)]
struct Compact<'a> {
    version: u64,
    ids: &'a [NodeId],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cuts: Vec<(NodeId, NodeId, Hint<'a>)>,
}

#[derive(Deserialize)]
struct Stored {
    version: u64,
    shown: Option<Shown>,
    #[serde(default)]
    ids: Vec<NodeId>,
    #[serde(default)]
    cuts: Vec<(NodeId, NodeId, Hint<'static>)>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Hint<'a> {
    Code(u64),
    Text(std::borrow::Cow<'a, str>),
}

impl<'a> Hint<'a> {
    fn of(command: &'a str) -> Self {
        match command {
            ALL => Self::Code(0),
            FIND => Self::Code(1),
            rows => rows
                .strip_prefix(ROWS)
                .and_then(|index| index.strip_suffix('-'))
                .and_then(|index| index.parse::<u64>().ok())
                .and_then(|index| index.checked_add(2))
                .map_or(Self::Text(rows.into()), Self::Code),
        }
    }

    fn command(self) -> String {
        match self {
            Self::Code(0) => ALL.into(),
            Self::Code(1) => FIND.into(),
            Self::Code(index) => format!("{ROWS}{}-", index - 2),
            Self::Text(text) => text.into_owned(),
        }
    }
}

pub(super) fn serialize<S: Serializer>(
    cursors: &BTreeMap<String, Cursor>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(cursors.len()))?;
    for (tab, cursor) in cursors {
        map.serialize_entry(
            tab,
            &Compact {
                version: cursor.version,
                ids: &cursor.shown.ids,
                cuts: cursor
                    .shown
                    .cuts
                    .iter()
                    .map(|cut| (cut.first, cut.last, Hint::of(&cut.command)))
                    .collect(),
            },
        )?;
    }
    map.end()
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Cursor>, D::Error> {
    Ok(BTreeMap::<String, Stored>::deserialize(deserializer)?
        .into_iter()
        .map(|(tab, stored)| {
            let shown = stored.shown.unwrap_or_else(|| Shown {
                ids: stored.ids,
                cuts: stored
                    .cuts
                    .into_iter()
                    .map(|(first, last, hint)| CutRegion {
                        first,
                        last,
                        command: hint.command(),
                    })
                    .collect(),
            });
            (
                tab,
                Cursor {
                    version: stored.version,
                    shown,
                },
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::daemon::caller_state::CallerState;

    #[test]
    fn legacy_cuts_round_trip_in_the_smaller_on_disk_format() {
        let cursor = Cursor {
            version: 4,
            shown: Shown {
                ids: vec![NodeId(8), NodeId(9)],
                cuts: [ALL, FIND, "tabref see --rows 5-", "custom"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, command)| CutRegion {
                        first: NodeId(index as u64),
                        last: NodeId(index as u64 + 1),
                        command: command.into(),
                    })
                    .collect(),
            },
        };
        let legacy = serde_json::json!({ "cursors": { "tab": cursor } });
        let decoded: CallerState = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(decoded.cursors["tab"], cursor);
        let bytes = serde_json::to_vec(&decoded).unwrap();
        let restored: CallerState = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(restored.cursors, decoded.cursors);
        assert!(bytes.len() < legacy.to_string().len());
    }
}
