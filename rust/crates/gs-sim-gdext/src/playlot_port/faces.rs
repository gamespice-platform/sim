//! `GSSimPlaylotFaces`: what a frame does to every player's body, one call a frame: turned the way it looks (or the way
//! its vehicle faces), told how it moves and what it holds, and its beacon moved on.

use godot::builtin::AnyDictionary;
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use super::{object, rows};
use crate::names::{held, names, read, write};
use crate::player_present::{self as present, Motion, Moving, Posed};
use crate::stock::Stock;

names!(Keys {
    beacon,
    beacon_marker,
    character,
    downed,
    equipped,
    equipped_id = "_id",
    face,
    face_basis,
    face_body,
    first_person,
    hold_id = "_hold_id",
    hold_kind = "_hold_kind",
    is_body_visible,
    local_view,
    look_up_hold = "_on_hold_changed",
    move_person,
    multi_mode,
    multi_raised,
    new_marker = "_make_beacon_marker",
    parts = "_parts",
    present_beacon,
    ride_node,
    rides = "riding",
    rig,
    seated_pose = "_seated_pose",
    set_hold,
    zee_world,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static PLAYERS: Stock = Stock::new("playlot_player_base.gd", &["face_body"]);
static BEACONS: Stock = Stock::new("playlot_player.gd", &["present_beacon"]);
const FACE: u32 = 1;
const FACE_BASIS: u32 = 2;
const MOVE_PERSON: u32 = 4;
const SET_HOLD: u32 = 8;
const IS_VISIBLE: u32 = 16;
static CHARACTERS: Stock = Stock::new(
    "playlot_character.gd",
    &[
        "face",
        "face_basis",
        "move_person",
        "set_hold",
        "is_body_visible",
    ],
);
static MODELS: Stock = Stock::new("zee_world_model.gd", &["equipped"]);

/// `GSHumanoidFigure.Hold`.
const HOLD_NONE: i64 = 0;
const HOLD_GUN: i64 = 1;
/// `GSHumanoidOwnView.THIRD`: the whole body is drawn.
const THIRD: i64 = 0;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotFaces {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPlaylotFaces {
    /// Presents every body in `players` (id to player). Returns `[shown, figures, speeds, deltas]`: how many bodies are
    /// drawn whole, and what `GSHumanoidFigureBatch.animate_all` poses. A player whose class overrides `face_body` is
    /// presented by it, unless `stock` (the stock method itself is asking).
    #[func]
    pub(crate) fn present(&self, players: AnyDictionary, stock: bool) -> VarArray {
        crate::calls::hit("GSSimPlaylotFaces.present");
        let mut posed = Posed::default();
        let mut shown = 0_i64;
        KEYS.with(|k| {
            for (_, value) in rows(&players) {
                let Some(mut player) = in_tree(&value) else {
                    continue;
                };
                if !stock && PLAYERS.own(&player) != 0 {
                    player.call(&k.face_body, &[]);
                } else {
                    face(k, &mut player, &mut posed);
                }
                if held::<Node>(&player, &k.character).is_some_and(|c| drawn_whole(k, &c)) {
                    shown += 1;
                }
            }
        });
        varray![shown, &posed.figures, &posed.speeds, &posed.deltas]
    }

    /// Moves every player's beacon marker on by `delta`. Returns where a new ripple started, for the ping. The marker of
    /// `eyes`, the player the camera looks out of, has its column hidden. A player whose class overrides
    /// `present_beacon` is drawn by it, unless `stock`.
    #[func]
    pub(crate) fn beacons(
        &self,
        players: AnyDictionary,
        eyes: Variant,
        delta: f64,
        stock: bool,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimPlaylotFaces.beacons");
        let eyes = object(&eyes).map(|e| e.instance_id());
        let mut pings = PackedVector3Array::new();
        KEYS.with(|k| {
            for (_, value) in rows(&players) {
                let Some(mut player) = in_tree(&value) else {
                    continue;
                };
                let local = eyes == Some(player.instance_id());
                let pinged = if !stock && BEACONS.own(&player) != 0 {
                    let args = [delta.to_variant(), local.to_variant()];
                    player.call(&k.present_beacon, &args).booleanize()
                } else {
                    beacon(k, &mut player, local, delta)
                };
                if pinged {
                    pings.push(spot(&player));
                }
            }
        });
        pings
    }
}

fn in_tree(value: &Variant) -> Option<Gd<Node>> {
    object(value)?
        .try_cast::<Node>()
        .ok()
        .filter(|n| n.is_inside_tree())
}

fn movement(player: &Gd<Node>) -> Option<Moving> {
    let player = player.clone().upcast::<Object>();
    Some(present::moving(&present::state(&present::controller(
        &player,
    )?)?))
}

/// Where the simulation has `player`, or its node when it has no controller.
fn spot(player: &Gd<Node>) -> Vector3 {
    movement(player).map_or_else(
        || {
            player
                .clone()
                .try_cast::<Node3D>()
                .map(|n| n.get_global_position())
                .unwrap_or_default()
        },
        |m| m.position,
    )
}

fn figure_of(k: &Keys, character: &Gd<Node>) -> Option<Gd<Node>> {
    held::<Node>(character, &k.parts)?.get_node_or_null("Figure")
}

fn face(k: &Keys, player: &mut Gd<Node>, posed: &mut Posed) {
    let Some(mut character) = held::<Node>(player, &k.character) else {
        return;
    };
    let Some(moving) = movement(player) else {
        return;
    };
    let own = CHARACTERS.own(&character);
    turn(k, player, &mut character, own, moving.yaw);

    let hold = hold_of(k, player);
    let mut motion = Motion {
        speed: moving.speed(),
        vertical: f64::from(moving.velocity.y),
        on_floor: moving.grounded,
        crouched: moving.crouch > 0.5,
        downed: read(player, &k.downed),
        seated: false,
        aim: moving.pitch.to_radians(),
    };
    let figure = figure_of(k, &character);
    if own & MOVE_PERSON != 0 {
        let told = vdict! {
            "speed" => motion.speed,
            "vertical" => motion.vertical,
            "on_floor" => motion.on_floor,
            "crouched" => motion.crouched,
            "downed" => motion.downed,
            "aim" => motion.aim,
        };
        character.call(&k.move_person, &[told.to_variant()]);
    } else if let Some(mut figure) = figure.clone() {
        if read::<bool>(&character, &k.seated_pose) {
            // The made sitting pose: thighs along the cushion, shins hanging, whatever the car's speed.
            motion.seated = true;
            motion.crouched = false;
            motion.on_floor = true;
            motion.speed = 0.0;
        }
        let step = present::frame_delta(&mut figure);
        present::set_motion(&mut figure, &motion);
        posed.add(&figure, motion.speed, step);
    }
    if own & SET_HOLD != 0 {
        character.call(&k.set_hold, &[hold.to_variant()]);
    } else if let Some(mut figure) = figure {
        present::set_hold(&mut figure, hold);
    }
}

/// [`turn`] for the tick, which does nothing else to the body.
pub(super) fn turn_body(player: &Gd<Node>, character: &mut Gd<Node>, yaw: f64) {
    let own = CHARACTERS.own(character);
    KEYS.with(|k| turn(k, player, character, own, yaw));
}

/// A rider's body faces the vehicle, whoever is looking where. Everybody else's faces where they look.
fn turn(k: &Keys, player: &Gd<Node>, character: &mut Gd<Node>, own: u32, yaw: f64) {
    let ride = if read::<bool>(player, &k.rides) {
        held::<Node3D>(player, &k.ride_node).filter(|r| r.is_inside_tree())
    } else {
        None
    };
    let rig = held::<Node3D>(character, &k.rig);
    if let Some(ride) = ride {
        let basis = ride.get_global_basis();
        if own & FACE_BASIS != 0 {
            character.call(&k.face_basis, &[basis.to_variant()]);
        } else if let Some(mut rig) = rig.filter(|r| r.is_inside_tree()) {
            rig.set_global_basis(basis.orthonormalized());
        }
        return;
    }
    let yaw = yaw.to_radians();
    if own & FACE != 0 {
        character.call(&k.face, &[yaw.to_variant()]);
    } else if let Some(mut rig) = rig {
        // The whole rotation, not only its yaw: a ride leaves the car's pitch and roll on the rig.
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        rig.set_rotation(Vector3::new(0.0, yaw as f32, 0.0));
    }
}

/// The arms the body holds its weapon with. The script looks a weapon up once, when it changes.
fn hold_of(k: &Keys, player: &mut Gd<Node>) -> i64 {
    // The selector's raised arm: the gun hold, so the avatar shows the bracelet lifted to be read.
    if read::<bool>(player, &k.multi_raised) && read::<i64>(player, &k.multi_mode) >= 0 {
        return HOLD_GUN;
    }
    let Some(mut model) = held::<Node3D>(player, &k.zee_world).filter(|m| m.is_visible()) else {
        return HOLD_NONE;
    };
    let id = if MODELS.own(&model) != 0 {
        model.call(&k.equipped, &[])
    } else {
        model.get(&k.equipped_id)
    };
    let id = id.try_to_relaxed::<StringName>().unwrap_or_default();
    if id != read::<StringName>(player, &k.hold_id) {
        player.call(&k.look_up_hold, &[id.to_variant()]);
    }
    read(player, &k.hold_kind)
}

fn drawn_whole(k: &Keys, character: &Gd<Node>) -> bool {
    if CHARACTERS.own(character) & IS_VISIBLE != 0 {
        return character.clone().call(&k.is_body_visible, &[]).booleanize();
    }
    held::<Node3D>(character, &k.rig).is_some_and(|rig| rig.is_visible())
        && figure_of(k, character).is_none_or(|f| read::<i64>(&f, &k.first_person) == THIRD)
}

fn beacon(k: &Keys, player: &mut Gd<Node>, local: bool, delta: f64) -> bool {
    let marker = held::<Node3D>(player, &k.beacon_marker);
    if !read::<bool>(player, &k.beacon) {
        if let Some(mut old) = marker {
            old.queue_free();
            player.set(&k.beacon_marker, &Variant::nil());
        }
        return false;
    }
    let marker = marker.or_else(|| {
        player.call(&k.new_marker, &[]);
        held(player, &k.beacon_marker)
    });
    let Some(mut marker) = marker else {
        return false;
    };
    if read::<bool>(&marker, &k.local_view) != local {
        write(&mut marker, &k.local_view, local);
    }
    marker.set_global_position(spot(player));
    present::advance(&mut marker, delta)
}
