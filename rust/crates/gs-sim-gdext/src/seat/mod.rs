//! What a game says over the wire about every player it seats: one table per game, one evaluator for all of them.

mod rows;
mod wire;

#[cfg(feature = "playlot")]
pub(crate) use wire::GSSimSeatWire;
