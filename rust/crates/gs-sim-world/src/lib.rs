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
mod flashlight;
mod flat_walls;
mod game;
mod guests;
mod limit;
mod pickups;
mod player;
mod projectiles;
mod shots;
mod stomps;
mod systems;
mod turn;
mod walls;
mod zones;

pub use aim::{Ads, Handling, WallGun, along, look_basis};
pub use flashlight::{Lamp, Torch};
pub use flat_walls::FlatWalls;
pub use game::{Game, Standing};
pub use guests::Guest;
pub use pickups::{Gives, Picked, Pickup, Pickups};
pub use player::{Extras, Order, Player};
pub use projectiles::{Flown, Projectile, Projectiles, Shell, What};
pub use shots::{Blast, Claim, Combat, Field, History, Hurt, Rig, Shown, Target};
pub use stomps::{Rules as StompRules, Stomped, Stomps};
pub use systems::Systems;
pub use turn::{Fired, Rules, Site, Stance, World};
pub use walls::{MirrorWalls, Surface, Walls};
pub use zones::{Hull, Zone, Zones};
