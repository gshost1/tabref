#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "conformance/live/actions.rs"]
mod actions;
#[path = "conformance/live/changes.rs"]
mod changes;
mod common;
#[path = "conformance/live/harness.rs"]
mod harness;
#[path = "conformance/live/identity.rs"]
mod identity;
#[path = "conformance/live/network.rs"]
mod network;
#[path = "conformance/live/observations.rs"]
mod observations;
#[path = "conformance/live/server.rs"]
mod server;
#[path = "conformance/live/targets.rs"]
mod targets;
#[path = "conformance/live/waits.rs"]
mod waits;
