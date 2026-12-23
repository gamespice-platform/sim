//! A player's weapons as native state: what gs-weapon's `GSWeaponArsenal` keeps (slots, the shelf behind each slot,
//! ammo pools, the use, reload, switch, burst, charge and buffer clocks) and what its stock behaviours answer for one
//! use. The script arsenal stays the reference; the rules here follow it line by line and in its order.
//!
//! Nothing here belongs to one game. A game sends its weapon definitions once as [`Def`]s (a fitted weapon is its own
//! `Def`), then runs [`Arsenal::simulate`] once per player per tick and reads the [`Event`]s and the [`Use`].

mod act;
mod arsenal;
mod carry;
mod def;
mod hold;
mod turn;

pub use act::{Bash, Kind, Spawn, Use};
pub use arsenal::{Arsenal, Carry, Event, Pools, Rules, Slot};
pub use carry::{Dropped, Refused};
pub use def::{Action, Ballistics, Def, Mode, RecoilRow, ticks_at};
pub use hold::{CLOCKS, HELD};
pub use turn::{Command, Context, Posed, Turn, button};
