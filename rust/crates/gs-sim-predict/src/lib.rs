//! What gs-net's `GSNetPredictor` keeps and decides on a client, without the engine: the values each predicted tick
//! produced, whether the server's values match them, the inputs a replay runs on, and the correction being eased out.
//! The script stays the specification; vector maths is single precision in the engine's order, the rest double.

mod inputs;
mod rules;
mod track;

pub use inputs::Inputs;
pub use rules::{Rule, Seen};
pub use track::{Counters, Predictor, Reason, Settled, Tuning};
