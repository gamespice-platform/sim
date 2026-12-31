//! `GSSimHideDraw`: everybody of Hide & Seek drawn for one frame (`HsClientView.present_frame`), one call a frame.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::names::{names, read};
use crate::player_present::{self as present, Posed, crowd};
use crate::stock::Stock;

names!(Keys {
    beacon,
    is_alive,
    marked,
    present_beacon,
    present_body,
    side_colour,
    sides,
    team_of,
    watching,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const BODY: u32 = 1;
const BEACON: u32 = 2;
const ATLAS: u32 = 4;
const ALIVE: u32 = 8;
static PLAYERS: Stock = Stock::new(
    "hs_player.gd",
    &["present_body", "present_beacon", "_atlas", "is_alive"],
);
static GAMES: Stock = Stock::new("hs_game.gd", &["team_of", "side_colour"]);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHideDraw {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHideDraw {
    /// Every figure and beacon. `colours` is nobody's, the hiders' and the seekers'; `batch` is handed to a player class
    /// with its own `present_body`. Returns `[shown, figures, speeds, deltas]`.
    #[func]
    #[allow(clippy::too_many_arguments)] // the frame's own state, one call
    pub(crate) fn present(
        &self,
        mut game: Gd<Object>,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        watched: Option<Gd<Object>>,
        batch: Variant,
        colours: PackedColorArray,
        first_person: bool,
        networked: bool,
        delta: f64,
        period: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimHideDraw.present");
        KEYS.with(|k| {
            let asked = GAMES.own(&game) != 0;
            let sides = crate::any_dict::element(&game.get(&k.sides));
            let mut posed = Posed::default();
            let mut shown = 0;
            for (id, mut player) in crowd::everybody(&players) {
                let Ok(node) = player.clone().try_cast::<Node>() else {
                    continue;
                };
                if !node.is_inside_tree() {
                    continue;
                }
                let mine = own.as_ref() == Some(&player);
                let hidden = (mine && first_person) || watched.as_ref() == Some(&player);
                let at = crowd::drawn(
                    &player,
                    present::controller(&player).as_ref(),
                    networked && !mine,
                );
                let colour = if asked {
                    let side = game.call(&k.team_of, &[id]);
                    game.call(&k.side_colour, &[side])
                        .try_to()
                        .unwrap_or(Color::WHITE)
                } else {
                    let side = sides
                        .get(&id)
                        .map_or(0, |s| s.try_to_relaxed::<i64>().unwrap_or(0));
                    let of = usize::try_from(side).unwrap_or(0);
                    let nobody = colours.get(0).unwrap_or(Color::WHITE);
                    colours.get(of).unwrap_or(nobody)
                };
                let theirs = PLAYERS.own(&player);
                let drawn = if theirs & BODY != 0 {
                    let args = [
                        hidden.to_variant(),
                        at.to_variant(),
                        colour.to_variant(),
                        batch.clone(),
                    ];
                    player.call(&k.present_body, &args).booleanize()
                } else {
                    body(
                        k,
                        &mut player,
                        hidden,
                        at,
                        colour,
                        theirs & ATLAS != 0,
                        &mut posed,
                    )
                };
                shown += i64::from(drawn);
                let local = mine && first_person;
                if theirs & BEACON != 0 {
                    let args = [
                        delta.to_variant(),
                        at.to_variant(),
                        local.to_variant(),
                        period.to_variant(),
                    ];
                    player.call(&k.present_beacon, &args);
                } else {
                    marker(k, &mut player, delta, at, local, period);
                }
            }
            crowd::answer(shown, posed)
        })
    }

    /// One player's figure (`HsPlayer.present_body`), its dress always looked at. Returns the same list.
    #[func]
    fn present_body(
        &self,
        mut player: Gd<Object>,
        hidden: bool,
        at: Vector3,
        colour: Color,
    ) -> VarArray {
        crate::calls::hit("GSSimHideDraw.present_body");
        let mut posed = Posed::default();
        let shown = KEYS.with(|k| body(k, &mut player, hidden, at, colour, true, &mut posed));
        crowd::answer(i64::from(shown), posed)
    }

    /// One player's beacon (`HsPlayer.present_beacon`). Returns whether it pinged.
    #[func]
    fn present_beacon(
        &self,
        mut player: Gd<Object>,
        delta: f64,
        at: Vector3,
        local_view: bool,
        period: f64,
    ) -> bool {
        crate::calls::hit("GSSimHideDraw.present_beacon");
        KEYS.with(|k| marker(k, &mut player, delta, at, local_view, period))
    }

    /// Where one player is drawn (`HsClientView.drawn_position`).
    #[func]
    fn drawn_position(&self, player: Gd<Object>, remote: bool) -> Vector3 {
        crate::calls::hit("GSSimHideDraw.drawn_position");
        crowd::drawn(&player, present::controller(&player).as_ref(), remote)
    }
}

fn body(
    k: &Keys,
    player: &mut Gd<Object>,
    hidden: bool,
    at: Vector3,
    colour: Color,
    redress: bool,
    posed: &mut Posed,
) -> bool {
    let shown = !hidden && alive(k, player) && !read::<bool>(player, &k.watching);
    let Some(mut figure) = crowd::figure(player, shown, &colour.to_variant(), redress) else {
        return false;
    };
    if shown && let Some(state) = present::controller(player).and_then(|c| present::state(&c)) {
        crowd::pose(&mut figure, at, &present::moving(&state), posed);
    }
    shown
}

fn marker(
    k: &Keys,
    player: &mut Gd<Object>,
    delta: f64,
    at: Vector3,
    local_view: bool,
    period: f64,
) -> bool {
    let on =
        (read::<bool>(player, &k.beacon) || read::<bool>(player, &k.marked)) && alive(k, player);
    let Some(mut marker) = crowd::marker(player, on, &[period.to_variant()]) else {
        return false;
    };
    crowd::beacon(&mut marker, at, local_view, delta)
}

/// `HsPlayer.is_alive`, asked of a class with its own.
fn alive(k: &Keys, player: &mut Gd<Object>) -> bool {
    if PLAYERS.own(player) & ALIVE != 0 {
        return player.call(&k.is_alive, &[]).booleanize();
    }
    crowd::alive(player)
}
