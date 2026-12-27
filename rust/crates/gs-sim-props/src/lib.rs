//! The per-tick side of a map's physics props, without an engine. The engine stays the solver: [`Field`] is given where
//! the bodies are and answers with [`Order`]s for them and [`Event`]s for the game. [`net`] is the wire, [`glide`] the
//! copies a client draws.

mod field;
pub mod glide;
pub mod net;
mod rules;
pub mod way;
mod wind;

pub use field::{Event, Field, Motion, Order, Person, What};
pub use rules::{Def, Explode, Rules};
