mod legacy;
mod mirror;
mod shared;

pub use legacy::{LegacyEngine, outline_of};
#[cfg(test)]
pub(crate) use legacy::{assert_fixture_round_trip, assert_outline_round_trip};
pub use mirror::replay;
pub use mirror::{MirrorConnection, MirrorEngine, MirrorModelStore, ModelHistory};
