#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use tabref_core::contract::{
    Action, ActionOutcome, Block, Control, HIDDEN_VALUE, Item, Look, NodeId, PageModel, Refusal,
    Since, TabInfo,
};

#[path = "../src/view/v03/mod.rs"]
mod v03;

#[path = "../src/daemon/caller_state/notes.rs"]
mod caller_notes;

use v03::reply::{
    ActionReply, Cursor, Delta, DownloadDisplay, ErrorInput, ErrorText, NewTab, RefusalContext,
    Reply, action_json, display_refusal, error_json, note_receipt, render_action, render_delta,
    render_error, render_view_reply,
};
use v03::{RefBook, ViewOptions};

#[derive(Deserialize)]
struct Replay {
    command: String,
    session: Session,
    #[serde(flatten)]
    case: Case,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Session {
    next: u32,
    refs: HashMap<String, HashMap<u64, u32>>,
    tab: String,
    cursor: Option<Cursor>,
    notes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Case {
    View {
        model: PageModel,
        #[serde(default)]
        options: ViewOptions,
    },
    Delta {
        look: Look,
        before: Option<PageModel>,
    },
    Action {
        action: Action,
        outcome: Box<ActionOutcome>,
        look: Look,
        before: Option<PageModel>,
        url_before: Option<String>,
        since_cursor: Option<Box<Since>>,
        #[serde(default)]
        secrets: Vec<String>,
        new_tab: Option<Box<RecordedTab>>,
        #[serde(default)]
        downloads: BTreeMap<String, DownloadDisplay>,
    },
    Refusal {
        refusal: Refusal,
        look: Look,
        before: Option<PageModel>,
        target: Option<NodeId>,
        action: Option<Action>,
        secret: Option<String>,
        fallback: Option<ErrorText>,
    },
    Error {
        error: RecordedError,
        look: Option<Look>,
    },
    Note {
        pin: Option<String>,
        #[serde(default)]
        clear: bool,
    },
    WaitSatisfied {
        args: String,
    },
}

#[derive(Deserialize)]
struct RecordedTab {
    tab: TabInfo,
    look: Look,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RecordedError {
    Code { code: String, text: ErrorText },
    TabBusy,
    MalformedRef { reference: String },
    WaitTimeout { text: String, seconds: u64 },
    NoteTooLong,
    Usage { text: String },
}

impl RecordedError {
    fn input(&self) -> ErrorInput<'_> {
        match self {
            Self::Code { code, text } => ErrorInput::Code(code, text.clone()),
            Self::TabBusy => ErrorInput::TabBusy,
            Self::MalformedRef { reference } => ErrorInput::MalformedRef(reference),
            Self::WaitTimeout { text, seconds } => ErrorInput::WaitTimeout {
                text,
                seconds: *seconds as f64,
            },
            Self::NoteTooLong => ErrorInput::NoteTooLong,
            Self::Usage { text } => ErrorInput::Usage(text),
        }
    }
}

fn replay(replay: Replay, json_golden: &Path, differences: &mut String) -> Reply {
    let session = replay.session;
    let refs = session
        .refs
        .into_iter()
        .map(|(tab, refs)| {
            (
                tab,
                refs.into_iter()
                    .map(|(id, number)| (NodeId(id), number))
                    .collect(),
            )
        })
        .collect();
    let mut refs = RefBook::memory(&session.tab, session.next, refs);
    let delta = |look, before| Delta {
        look,
        before,
        since: None,
        cursor: session.cursor.as_ref(),
        receipt_target: None,
    };
    match replay.case {
        Case::View { model, options } => {
            let view = render_view_reply(&model, &options, &session.notes, &mut refs);
            Reply::text(view.lines, String::new(), Some((model.tab, view.cursor)))
        }
        Case::Delta { look, before } => {
            let rendered = render_delta(delta(&look, before.as_ref()), &mut refs);
            Reply::text(
                rendered.lines,
                String::new(),
                Some((look.model.tab, rendered.cursor)),
            )
        }
        Case::Action {
            action,
            outcome,
            look,
            before,
            url_before,
            since_cursor,
            secrets,
            new_tab,
            downloads,
        } => {
            let input = ActionReply {
                action: &action,
                outcome: &outcome,
                look: &look,
                before: before.as_ref(),
                url_before: url_before
                    .as_deref()
                    .or_else(|| before.as_ref().map(|model| model.url.as_str()))
                    .unwrap_or(&look.model.url),
                cursor: session.cursor.as_ref(),
                since_cursor: since_cursor.as_deref(),
                notes: &session.notes,
                new_tab: new_tab.as_deref().map(|tab| NewTab {
                    tab: &tab.tab,
                    look: &tab.look,
                }),
                downloads: &downloads,
            };
            let reply = render_action(&input, &mut refs);
            let json = action_json(&replay.command, &reply, &input, &refs);
            let value = serde_json::to_value(&json).unwrap();
            assert_eq!(value["digest"], reply.digest);
            if let Some(since) = since_cursor.as_ref()
                && value["data"]["changes"]["changes"]["from"]
                    != serde_json::to_value(since).unwrap()["changes"]["from"]
            {
                let _ = writeln!(
                    differences,
                    "{}: data.changes does not start at the caller cursor",
                    json_golden.display()
                );
            }
            let wire = serde_json::to_string(&json).unwrap();
            if !secrets.is_empty() {
                let data = serde_json::to_value(&json).unwrap()["data"].clone();
                assert_eq!(
                    data["view"]["body"]["items"][0]["control"]["value"],
                    HIDDEN_VALUE
                );
                assert_eq!(data["outcome"]["readback"]["field"]["value"], HIDDEN_VALUE);
                for changes in [&data["changes"], &data["outcome"]["changes"]] {
                    let value = &changes["changes"]["records"][0]["value"];
                    assert_eq!(value["old"], "");
                    assert_eq!(value["new"], HIDDEN_VALUE);
                }
            }
            for secret in secrets {
                assert!(!wire.contains(&secret), "unmasked fixture secret in JSON");
            }
            assert!(wire.find("\"digest\":").unwrap() < wire.find("\"data\":").unwrap());
            if json_golden.exists() {
                diff(json_golden, &format!("{wire}\n"), differences);
            }
            reply
        }
        Case::Refusal {
            refusal,
            look,
            before,
            target,
            action,
            secret,
            fallback,
        } => {
            let control = target.and_then(|id| {
                before.iter().chain([&look.model]).find_map(|model| {
                    control_at(&model.body, id).or_else(|| control_at(&model.dialogs, id))
                })
            });
            let display = display_refusal(
                &refusal,
                &mut RefusalContext {
                    model: &look.model,
                    target: control,
                    refs: &mut refs,
                    fallback: fallback.as_ref(),
                },
            )
            .unwrap_or_else(|| panic!("missing refusal detail for {:?}", refusal.code));
            if refusal.code == tabref_core::contract::RefusalCode::CdpNodeGone {
                assert_eq!(display.code, "cdp_node_gone");
            }
            if matches!(
                refusal.code,
                tabref_core::contract::RefusalCode::CdpOptionUnavailable
                    | tabref_core::contract::RefusalCode::CdpOptionAmbiguous
                    | tabref_core::contract::RefusalCode::CdpNotEditable
            ) {
                assert_eq!(
                    display.details["engine_code"],
                    serde_json::to_value(refusal.code).unwrap()
                );
            }
            let reply = render_error(
                &display,
                &session.notes,
                Some(delta(&look, before.as_ref())),
                &mut refs,
            );
            assert!(reply.cursor.is_none(), "refusals cannot advance the cursor");
            let envelope = error_json(&replay.command, &reply, &display, action.as_ref(), control);
            let json = serde_json::to_value(&envelope).unwrap();
            assert_eq!(json["error"]["code"], display.code);
            assert_eq!(json["error"]["details"], display.details);
            assert_eq!(json["digest"], reply.digest);
            if secret.is_some() || json_golden.exists() {
                let wire = serde_json::to_string(&envelope).unwrap();
                if let Some(secret) = secret {
                    assert!(
                        !wire.contains(&secret),
                        "unmasked fixture secret in error JSON"
                    );
                    assert_eq!(json["command"], "tabref do fill <redacted>");
                }
                if json_golden.exists() {
                    diff(json_golden, &format!("{wire}\n"), differences);
                }
            }
            reply
        }
        Case::Error { error, look } => render_error(
            &error.input().display(),
            &session.notes,
            look.as_ref().map(|look| delta(look, None)),
            &mut refs,
        ),
        Case::Note { pin, clear } => {
            let step = if clear {
                caller_notes::NoteStep::Clear
            } else {
                caller_notes::NoteStep::Pin(pin.unwrap())
            };
            match step.apply(&mut session.notes.clone()) {
                Ok(result) => {
                    let receipt = note_receipt(result.count, result.dropped.as_deref());
                    Reply::text(vec![receipt.clone()], receipt, None)
                }
                Err(_) => render_error(
                    &ErrorInput::NoteTooLong.display(),
                    &session.notes,
                    None,
                    &mut refs,
                ),
            }
        }
        Case::WaitSatisfied { args } => v03::reply::render_wait_satisfied(&args, &session.notes),
    }
}

fn control_at(block: &Block, id: NodeId) -> Option<&Control> {
    block.items.iter().find_map(|item| match item {
        Item::Control(control) if control.id == id => Some(control),
        Item::Block(block) => control_at(block, id),
        _ => None,
    })
}

#[test]
fn reply_goldens_match() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/0.3/reply");
    let mut files: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    assert!(files.len() >= 45, "only {} reply goldens", files.len());
    let mut differences = String::new();
    for path in files {
        let fixture: Replay = serde_json::from_slice(&fs::read(&path).unwrap())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(!fixture.command.is_empty(), "{}", path.display());
        let reply = replay(fixture, &path.with_extension("wire"), &mut differences);
        diff(&path.with_extension("txt"), &reply.text, &mut differences);
        let digest = path.with_extension("digest");
        if digest.exists() || !reply.digest.is_empty() {
            diff(&digest, &format!("{}\n", reply.digest), &mut differences);
        }
    }
    assert!(differences.is_empty(), "{differences}");
}

fn diff(path: &Path, actual: &str, output: &mut String) {
    let expected =
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    if expected == actual {
        return;
    }
    let _ = writeln!(output, "--- {}\n+++ replay", path.display());
    for (index, (expect, actual)) in expected
        .split_inclusive('\n')
        .map(Some)
        .chain(std::iter::repeat(None))
        .zip(
            actual
                .split_inclusive('\n')
                .map(Some)
                .chain(std::iter::repeat(None)),
        )
        .take_while(|(expect, actual)| expect.is_some() || actual.is_some())
        .enumerate()
    {
        if expect != actual {
            let _ = writeln!(output, "@@ {} @@\n-{:?}\n+{:?}", index + 1, expect, actual);
        }
    }
}
