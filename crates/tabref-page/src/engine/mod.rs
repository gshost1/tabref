mod legacy;
mod shared;

pub use legacy::{LegacyEngine, outline_of};
#[cfg(test)]
pub(crate) use legacy::{assert_fixture_round_trip, assert_outline_round_trip};
