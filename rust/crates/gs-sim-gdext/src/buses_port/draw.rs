//! `GSSimBusesDraw`: everybody of Buses from Hell drawn for one frame (`BfhClientView.present_frame`), one call a frame.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::names::{held, names, read};
use crate::player_present::{self as present, crowd};
use crate::stock::Stock;

names!(Keys {
    beacon,
    beacon_on_bus = "_beacon_on_bus",
    beacon_pulsed,
    drawn_position,
    person,
    present_beacon,
    present_body,
    ridden,
    riding,
    show_on_bus = "_on_beacon_boarded",
    sides,
    team_of,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const BODY: u32 = 1;
const BEACON: u32 = 2;
const ATLAS: u32 = 4;
const PLACE: u32 = 8;
static PLAYERS: Stock = Stock::new(
    "bfh_player.gd",
    &[
        "present_body",
        "present_beacon",
        "_runner_atlas",
        "drawn_position",
    ],
);
static GAMES: Stock = Stock::new("bfh_game.gd", &["team_of"]);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusesDraw {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimBusesDraw {
    /// Every figure on foot and every beacon; `drivers` is the drivers' side. Returns how many figures are shown.
    #[func]
    fn present(
        &self,
        mut game: Gd<Object>,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        own_seen: bool,
        drivers: i64,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimBusesDraw.present");
        KEYS.with(|k| {
            let asked = GAMES.own(&game) != 0;
            let sides = crate::any_dict::element(&game.get(&k.sides));
            let mut shown = 0;
            for (id, mut player) in crowd::everybody(&players) {
                let mine = own.as_ref() == Some(&player);
                let hidden = mine && !own_seen;
                let side = if asked {
                    game.call(&k.team_of, &[id])
                        .try_to_relaxed::<i64>()
                        .unwrap_or(0)
                } else {
                    sides
                        .get(&id)
                        .map_or(0, |s| s.try_to_relaxed::<i64>().unwrap_or(0))
                };
                let theirs = PLAYERS.own(&player);
                let drawn = if theirs & BODY != 0 {
                    let args = [hidden.to_variant(), (side == drivers).to_variant()];
                    player.call(&k.present_body, &args).booleanize()
                } else {
                    body(k, &mut player, hidden, side == drivers, theirs & ATLAS != 0)
                };
                shown += i64::from(drawn);
                if theirs & BEACON != 0 {
                    player.call(&k.present_beacon, &[delta.to_variant(), mine.to_variant()]);
                } else {
                    marker(k, &mut player, delta, mine);
                }
            }
            shown
        })
    }

    /// One player's figure (`BfhPlayer.present_body`), its dress always looked at.
    #[func]
    fn present_body(&self, mut player: Gd<Object>, own_view: bool, driver_side: bool) -> bool {
        crate::calls::hit("GSSimBusesDraw.present_body");
        KEYS.with(|k| body(k, &mut player, own_view, driver_side, true))
    }

    /// One player's beacon (`BfhPlayer.present_beacon`).
    #[func]
    fn present_beacon(&self, mut player: Gd<Object>, delta: f64, own_view: bool) {
        crate::calls::hit("GSSimBusesDraw.present_beacon");
        KEYS.with(|k| marker(k, &mut player, delta, own_view));
    }
}

fn body(
    k: &Keys,
    player: &mut Gd<Object>,
    own_view: bool,
    driver_side: bool,
    redress: bool,
) -> bool {
    let shown = !own_view && !read::<bool>(player, &k.riding) && crowd::alive(player);
    let Some(mut figure) = crowd::figure(player, shown, &driver_side.to_variant(), redress) else {
        return false;
    };
    let state = present::controller(player).and_then(|c| present::state(&c));
    let (true, Some(state)) = (shown, state) else {
        return shown;
    };
    let now = present::moving(&state);
    #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
    figure.set_rotation(Vector3::new(0.0, now.yaw.to_radians() as f32, 0.0));
    // The head and the upper body follow where they look; the person measures the rest itself (`auto_animate`).
    if let Some(mut person) = held::<Node>(&figure, &k.person) {
        present::set_aim(&mut person, now.pitch.to_radians());
    }
    shown
}

/// The bus a player drives now.
fn bus(k: &Keys, player: &Gd<Object>) -> Option<Gd<Node3D>> {
    if read::<bool>(player, &k.riding) {
        held::<Node3D>(player, &k.ridden)
    } else {
        None
    }
}

fn marker(k: &Keys, player: &mut Gd<Object>, delta: f64, own_view: bool) {
    let on = read::<bool>(player, &k.beacon) && crowd::alive(player);
    let bus = bus(k, player);
    let on_bus = bus.is_some();
    let Some(mut marker) = crowd::marker(player, on, &[on_bus.to_variant()]) else {
        return;
    };
    // Boarding or leaving a bus resizes the marker that is already there: rebuilding it would restart its ping.
    if read::<bool>(player, &k.beacon_on_bus) != on_bus {
        player.call(&k.show_on_bus, &[on_bus.to_variant()]);
    }
    let at = if PLAYERS.own(player) & PLACE != 0 {
        player
            .call(&k.drawn_position, &[])
            .try_to()
            .unwrap_or_default()
    } else {
        let own = player.clone().try_cast::<Node3D>().ok();
        bus.or(own)
            .map_or(Vector3::ZERO, |n| n.get_global_position())
    };
    if crowd::beacon(&mut marker, at, own_view, delta) {
        player.emit_signal(&k.beacon_pulsed, &[at.to_variant()]);
    }
}
