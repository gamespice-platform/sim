//! The server's tick over whole players, with no engine types and nothing one game's own.
//!
//! [`World`] holds what a player keeps between ticks beside the player table (`gs_sim_players::state::States`) and the
//! motor's rows: weapons, sights, bash and switch clocks. [`World::turns`] runs every living player's turn after the
//! moves, in the script's order: the command, a late shot's aim, the switch a fired weapon owes, the slots a carry
//! allows, regeneration, then the weapon. What was fired waits in [`World::fired`] until everyone has moved.
//!
//! A player who carries a weapon only a script knows is left alone and named in [`World::scripted`]: the caller runs
//! that player on the script path.
//!
//! [`World::shots`] then resolves what was fired: bodies put back where the shooter saw them, pellets through walls and
//! bodies, splash, and the damage onto the player table. What came of it waits in [`World::combat`]. A shot only the
//! script can resolve is handed back by its index, with nothing changed.

mod aim;
mod limit;
mod player;
mod shots;
mod turn;
mod walls;

pub use aim::{Ads, Handling, along, look_basis};
pub use player::{Order, Player};
pub use shots::{Blast, Claim, Combat, Field, History, Hurt, Rig, Shown, Target};
pub use turn::{Fired, Rules, Site, Stance, World};
pub use walls::{MirrorWalls, Surface, Walls};
