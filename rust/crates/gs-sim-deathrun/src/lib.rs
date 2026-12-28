//! What game-deathrun works out for every stand-in runner of a tick and for every trap of a frame, to the bit of the
//! script it replaces (`_bot_run` and its helpers, `_bot_target_trap`, `pose_at_time`). Pure: the floor under a bot is
//! asked through a closure, and nodes are the binding's. A vector's arithmetic is `f32` in the engine's order; a
//! component the script reads widens to `f64`.

mod activator;
mod bot;
mod pose;
#[cfg(test)]
mod tests;
mod walk;

pub use activator::{Activators, Body, Order, Round, Trap};
pub use bot::{Bots, Button, Point, Rules, Runner, Step, choose_button};
pub use pose::{Posed, TrapPose};
pub use walk::{Walkway, World};
