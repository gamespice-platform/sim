//! `GSSimDeathrunDraw`: everybody of Deathrun drawn for one frame (`DrClientBase.present_frame`), one call a frame.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::side_of;
use crate::names::{held, names, read, write};
use crate::player_present::{self as present, Posed, crowd};
use crate::stock::Stock;

names!(Keys {
    arsenal,
    beacon,
    current = "_current",
    dealt,
    dealt_round,
    def,
    fire_kind,
    fire_seq,
    fired,
    held_as = "_held_as",
    is_alive,
    mirror_fire_kind,
    mirror_fired,
    mirror_slot,
    mirror_switching,
    mirrored,
    present_beacon,
    present_body,
    present_held = "_on_held_changed",
    seen_fire_seq = "_seen_fire_seq",
    side_colour,
    sides,
    slots = "_slots",
    switch_done = "_switch_done_tick",
    team_of,
    weapons,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const BODY: u32 = 1;
const BEACON: u32 = 2;
const ATLAS: u32 = 4;
const ALIVE: u32 = 8;
const HELD: u32 = 16;
const HELD_ID: u32 = 32;
static PLAYERS: Stock = Stock::new(
    "dr_player.gd",
    &[
        "present_body",
        "present_beacon",
        "_atlas",
        "is_alive",
        "_on_held_changed",
        "held_id",
    ],
);
static GAMES: Stock = Stock::new("dr_game.gd", &["team_of", "side_colour"]);

/// `ZeeWeaponNet.FIRE_SEQ_WRAP`.
const FIRE_SEQ_WRAP: i64 = 16;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathrunDraw {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimDeathrunDraw {
    /// Every figure and beacon. `colours` is nobody's, the runners' and the activators'; nobody of side `unseen` (0 for
    /// none) but `own` is drawn; `batch` is handed to a player class with its own `present_body`.
    /// Returns `[shown, figures, speeds, deltas]`.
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
        unseen: i64,
        first_person: bool,
        networked: bool,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimDeathrunDraw.present");
        KEYS.with(|k| {
            let asked = GAMES.own(&game) != 0;
            let sides = crate::any_dict::element(&game.get(&k.sides)).upcast_any_dictionary();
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
                let side = if asked {
                    game.call(&k.team_of, &[id])
                        .try_to_relaxed::<i64>()
                        .unwrap_or(0)
                } else {
                    side_of(&sides, &id)
                };
                let colour = if asked {
                    game.call(&k.side_colour, &[side.to_variant()])
                        .try_to()
                        .unwrap_or(Color::WHITE)
                } else {
                    let nobody = colours.get(0).unwrap_or(Color::WHITE);
                    usize::try_from(side)
                        .ok()
                        .and_then(|s| colours.get(s))
                        .unwrap_or(nobody)
                };
                // Whoever a spectator looks out of is hidden too: a camera inside a head draws the inside of it.
                let hidden = (mine && first_person)
                    || watched.as_ref() == Some(&player)
                    || (!mine && unseen != 0 && side == unseen);
                let at = crowd::drawn(
                    &player,
                    present::controller(&player).as_ref(),
                    networked && !mine,
                );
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
                if theirs & BEACON != 0 {
                    let args = [delta.to_variant(), at.to_variant(), mine.to_variant()];
                    player.call(&k.present_beacon, &args);
                } else {
                    marker(k, &mut player, delta, at, mine);
                }
            }
            crowd::answer(shown, posed)
        })
    }

    /// One player's figure (`DrPlayer.present_body`), its dress always looked at. Returns the same list.
    #[func]
    fn present_body(
        &self,
        mut player: Gd<Object>,
        hidden: bool,
        at: Vector3,
        colour: Color,
    ) -> VarArray {
        crate::calls::hit("GSSimDeathrunDraw.present_body");
        let mut posed = Posed::default();
        let shown = KEYS.with(|k| body(k, &mut player, hidden, at, colour, true, &mut posed));
        crowd::answer(i64::from(shown), posed)
    }

    /// One player's beacon (`DrPlayer.present_beacon`). Returns whether it pinged.
    #[func]
    fn present_beacon(
        &self,
        mut player: Gd<Object>,
        delta: f64,
        at: Vector3,
        local_view: bool,
    ) -> bool {
        crate::calls::hit("GSSimDeathrunDraw.present_beacon");
        KEYS.with(|k| marker(k, &mut player, delta, at, local_view))
    }

    /// Where one player is drawn (`DrClientBase.drawn_position`).
    #[func]
    fn drawn_position(&self, player: Gd<Object>, remote: bool) -> Vector3 {
        crate::calls::hit("GSSimDeathrunDraw.drawn_position");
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
    let shown = !hidden && alive(k, player);
    let Some(mut figure) = crowd::figure(player, shown, &colour.to_variant(), redress) else {
        return false;
    };
    if shown {
        weapon(k, player, &mut figure);
        if let Some(state) = present::controller(player).and_then(|c| present::state(&c)) {
            crowd::pose(&mut figure, at, &present::moving(&state), posed);
        }
    }
    shown
}

/// The rig this process shoots them with, when there is one, and what the hand holds as something to compare: it
/// changes when `DrPlayer.held_id` or the drawing does.
fn hand(k: &Keys, player: &Gd<Object>) -> (Option<Gd<Object>>, Vector4i) {
    let rig = held::<Object>(player, &k.weapons).or_else(|| {
        let node = player.clone().try_cast::<Node>().ok()?;
        node.get_node_or_null("Weapons").map(Gd::upcast)
    });
    #[allow(clippy::cast_possible_truncation)] // a slot, a round, and an id only ever compared
    if let Some(arsenal) = rig.as_ref().and_then(|r| held::<Object>(r, &k.arsenal)) {
        let slot: i64 = read(&arsenal, &k.current);
        let id = crate::any_dict::element(&arsenal.get(&k.slots))
            .get(slot)
            .and_then(|s| s.try_to::<Option<Gd<Object>>>().ok().flatten())
            .and_then(|s| held::<Object>(&s, &k.def))
            .map_or(0, |d| d.instance_id().to_i64());
        let switching = read::<i64>(&arsenal, &k.switch_done) >= 0;
        (
            rig,
            Vector4i::new(slot as i32, i32::from(switching), -1, id as i32),
        )
    } else if read::<bool>(player, &k.mirrored) {
        let dealt = player
            .get(&k.dealt)
            .try_to::<godot::builtin::AnyArray>()
            .map_or(0, |d| d.len());
        let now = Vector4i::new(
            read::<i64>(player, &k.mirror_slot) as i32,
            i32::from(read::<bool>(player, &k.mirror_switching)),
            dealt as i32,
            read::<i64>(player, &k.dealt_round) as i32,
        );
        (None, now)
    } else {
        (None, Vector4i::ZERO)
    }
}

/// What the hand of `player` holds, to compare (`hand`), or `None` for a class with its own `held_id`.
pub(crate) fn held_token(player: &Gd<Object>) -> Option<Vector4i> {
    if PLAYERS.own(player) & HELD_ID != 0 {
        return None;
    }
    KEYS.with(|k| Some(hand(k, player).1))
}

/// `DrPlayer.is_alive`.
pub(crate) fn lives(player: &mut Gd<Object>) -> bool {
    KEYS.with(|k| alive(k, player))
}

/// What the hand holds and whether it went off since the last frame: the script's `_on_held_changed` when the weapon or its
/// drawing changed, the figure's `fired` when there was a use.
fn weapon(k: &Keys, player: &mut Gd<Object>, figure: &mut Gd<Node3D>) {
    let mirrored = read::<i64>(player, &k.mirror_fired);
    let (rig, now) = hand(k, player);
    let (times, kind) = if let Some(rig) = &rig {
        let seq = read::<i64>(rig, &k.fire_seq) % FIRE_SEQ_WRAP;
        let seen: i64 = read(player, &k.seen_fire_seq);
        let times = if seen >= 0 {
            (seq - seen).rem_euclid(FIRE_SEQ_WRAP)
        } else {
            0
        };
        if seen != seq {
            write(player, &k.seen_fire_seq, seq);
        }
        (times, read::<i64>(rig, &k.fire_kind))
    } else if read::<bool>(player, &k.mirrored) {
        (mirrored, read::<i64>(player, &k.mirror_fire_kind))
    } else {
        (0, 0)
    };
    if mirrored != 0 {
        write(player, &k.mirror_fired, 0_i64);
    }
    // A class with its own `_on_held_changed` is asked every frame, as it always was.
    if read::<Vector4i>(player, &k.held_as) != now || PLAYERS.own(player) & HELD != 0 {
        write(player, &k.held_as, now);
        player.call(&k.present_held, &[]);
    }
    if times > 0 {
        figure.call(&k.fired, &[times.to_variant(), kind.to_variant()]);
    }
}

fn marker(k: &Keys, player: &mut Gd<Object>, delta: f64, at: Vector3, local_view: bool) -> bool {
    let on = read::<bool>(player, &k.beacon) && alive(k, player);
    let Some(mut marker) = crowd::marker(player, on, &[]) else {
        return false;
    };
    crowd::beacon(&mut marker, at, local_view, delta)
}

/// `DrPlayer.is_alive`, asked of a class with its own.
fn alive(k: &Keys, player: &mut Gd<Object>) -> bool {
    if PLAYERS.own(player) & ALIVE != 0 {
        return player.call(&k.is_alive, &[]).booleanize();
    }
    crowd::alive(player)
}
