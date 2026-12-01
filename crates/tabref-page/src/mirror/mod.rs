mod baseline;
mod injection;
mod lookup;
mod observer;
mod opaque;
pub(crate) mod password;
mod pierced;
mod sequence;
mod wire;

pub(crate) use injection::OBSERVER;
pub use lookup::NodeObject;
pub use observer::{FrameWorld, Mirror};
pub use wire::{
    Batch, Dump, Facts, Hello, Message, MirrorEvent, MirrorEventKind, Node, NodeId, NodeKind,
    Properties, Record, Rect, Resync, Subtree,
};

pub const OBSERVER_SOURCE: &str = include_str!("observer.js");
