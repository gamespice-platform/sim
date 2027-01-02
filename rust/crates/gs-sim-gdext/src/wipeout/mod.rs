//! Wipeout's own tick work, over the game's script objects.

mod after;
mod announcer;
mod bots;
mod camera;
mod client;
mod damage;
mod draw;
mod game;
mod gear;
mod hands;
#[cfg(all(
    feature = "brain",
    feature = "navjoin",
    feature = "navpoly",
    feature = "navroute"
))]
mod io_bot;
mod listen;
mod machines;
pub(crate) mod map;
#[cfg(feature = "survivors")]
pub(crate) mod module;
#[cfg(all(
    feature = "net_bits",
    feature = "snapshot",
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) mod net;
pub(crate) mod phase;
#[cfg(feature = "brain")]
mod race;
#[cfg(all(feature = "survivors", feature = "killview"))]
mod replay;
#[cfg(feature = "brain")]
pub(crate) mod runners;
mod stage;
mod ticker;
mod touch;
mod view;
pub(crate) mod walk;
pub(crate) mod watch;
mod weapons;

pub(crate) fn body_of(
    hands: &godot::prelude::Gd<godot::prelude::Object>,
    player: &godot::prelude::Gd<godot::prelude::Object>,
) -> Option<godot::prelude::VarDictionary> {
    let native = hands.clone().try_cast::<hands::GSSimWipeoutHands>().ok()?;
    let info = native.bind().body_of(player.clone());
    Some(info)
}
