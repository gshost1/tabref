use super::{Message, MirrorEventKind, NodeKind, Record};
use crate::mirror::sequence::Sequence;

const HELLO: &str = r#"{"t":"hello","v":1,"doc":"abc","seq":0,"url":"https://example.test/"}"#;
const BATCH: &str = r#"{
  "t":"batch","v":1,"doc":"abc","seq":1,"url":"https://example.test/",
  "records":[
    {"t":"children","target":1,"prev":9,"removed":[4],"added":[{"root":2,"nodes":[
      {"id":2,"k":"el","tag":"label","attrs":{},"kids":[3]},
      {"id":3,"k":"text","text":"hello"}
    ]}]},
    {"t":"attr","id":2,"name":"hidden","value":null},
    {"t":"text","id":3,"text":"world"},
    {"t":"prop","id":9,"value":"one","checked":false,"selectedIndex":0,"open":true}
  ]
}"#;
const RESYNC: &str = r#"{"t":"resync","doc":"abc","seq":2,"reason":"record_overflow"}"#;

fn decode(payload: &str) -> Message {
    serde_json::from_str(payload).unwrap()
}

#[test]
fn decode_wire_records() {
    assert!(matches!(decode(HELLO), Message::Hello(hello) if hello.seq == 0));
    let Message::Batch(batch) = decode(BATCH) else {
        panic!("expected batch");
    };
    let [
        Record::Children {
            target: 1,
            added,
            removed,
            prev: Some(9),
        },
        Record::Attr { value: None, .. },
        Record::Text { text, .. },
        Record::Prop { properties, .. },
    ] = batch.records.as_slice()
    else {
        panic!("unexpected records: {:?}", batch.records);
    };
    assert_eq!(removed, &[4]);
    assert_eq!(added[0].root, 2);
    assert_eq!(added[0].nodes[1].k, NodeKind::Text);
    assert_eq!(text, "world");
    assert_eq!(properties.checked, Some(false));
    assert_eq!(properties.selected_index, Some(0));
}

#[test]
fn sequence_gap_resyncs_and_the_next_sequence_can_be_read() {
    let mut sequence = Sequence::default();
    assert!(matches!(
        sequence.accept(decode(HELLO)),
        MirrorEventKind::Hello(_)
    ));
    let gap = BATCH.replace(r#""seq":1"#, r#""seq":3"#);
    assert!(matches!(
        sequence.accept(decode(&gap)),
        MirrorEventKind::Resync(resync) if resync.seq == 3 && resync.reason == "seq_gap"
    ));
    let next = BATCH.replace(r#""seq":1"#, r#""seq":4"#);
    assert!(
        matches!(sequence.accept(decode(&next)), MirrorEventKind::Batch(batch) if batch.seq == 4)
    );
}

#[test]
fn script_and_binding_overflow_signal_resync() {
    let mut sequence = Sequence::default();
    sequence.accept(decode(HELLO));
    sequence.accept(decode(BATCH));
    let overflow = sequence.binding_overflow();
    assert_eq!(overflow.doc, "abc");
    assert_eq!(overflow.seq, 1);
    assert_eq!(overflow.reason, "binding_overflow");
    assert!(matches!(
        sequence.accept(decode(RESYNC)),
        MirrorEventKind::Resync(resync) if resync.reason == "record_overflow"
    ));
}
