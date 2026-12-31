//! `GSSimWitchPeople`: mg-look-at-me's people as a frame draws them: who is in the same house, their bodies, their crowns
//! and their flashlight beams, and what the player at this screen hears of their own feet and doors.
//!
//! The players keep their figures and make them (`make_figure`, `make_crown`); the flashlight crowd keeps its beams.

use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::Node3D;
use godot::prelude::*;

use crate::any_dict::element;
use crate::names::{held, names, read, write};
use crate::player_present::{self as present, crowd};
use crate::stock::Stock;

/// Metres to a footfall, standing and crouched (`STRIDE`, `STRIDE_CROUCHED`).
const STRIDE: f64 = 2.0;
const STRIDE_CROUCHED: f64 = 1.4;
/// Further than this in one frame is a warp (a catch, a level change), not a step.
const WARP: f64 = 1.0;
/// `LmPlayer.EYE_HEIGHT`, and how much of it is left crouched.
const EYE_HEIGHT: f64 = 1.6;
const CROUCHED: f64 = 0.6;

const PRESENT_BODY: u32 = 1;
const EYE_POSITION: u32 = 2;
const LOOK_DIRECTION: u32 = 4;
static PLAYERS: Stock = Stock::new(
    "lm_player.gd",
    &["present_body", "eye_position", "look_direction"],
);

thread_local! {
    static KEYS: Keys = Keys::default();
}

names!(Keys {
    audio,
    beam_ids,
    beams = "_beams",
    crown,
    door,
    doors,
    doors_heard = "_doors_heard",
    doors_level = "_doors_level",
    eye_position,
    figure,
    flashlight,
    level,
    lit = "_lit",
    look_direction,
    make_crown,
    make_figure,
    opened,
    place,
    place_beams,
    position,
    present_body,
    render_state,
    retain,
    set_lit,
    step,
    stride = "_stride",
    stride_from = "_stride_from",
    won,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWitchPeople {}

#[godot_api]
impl GSSimWitchPeople {
    /// Everybody in [param players] for the eyes of [param player]: drawn when in the same house, posed, and their beam
    /// placed in [param crowd] (a GSFlashlightCrowd). Returns `[shown, figures, speeds, deltas]` for
    /// `GSHumanoidFigureBatch.animate_all`.
    #[func]
    pub(crate) fn people(
        &self,
        players: AnyDictionary,
        player: Gd<Object>,
        crowd: Option<Gd<Object>>,
        third_person: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimWitchPeople.people");
        KEYS.with(|k| {
            let everybody = crowd::everybody(&players);
            let level: i64 = read(&player, &k.level);
            let mut posed = present::Posed::default();
            let mut shown = 0;
            for (_, other) in &everybody {
                let here = read::<i64>(other, &k.level) == level;
                shown += i64::from(here);
                if let Ok(mut node) = other.clone().try_cast::<Node3D>()
                    && node.is_visible() != here
                {
                    node.set_visible(here);
                }
                let mine = *other == player;
                let own_view = mine && !third_person;
                if PLAYERS.own(other) & PRESENT_BODY != 0 {
                    other
                        .clone()
                        .call(&k.present_body, &[own_view.to_variant(), mine.to_variant()]);
                } else {
                    present_one(other, own_view, mine, &mut posed, k);
                }
            }
            if let Some(mut crowd) = crowd {
                beams(&everybody, &player, level, &mut crowd, k);
            }
            crowd::answer(shown, posed)
        })
    }

    /// One player's body, as `people` draws it; the same answer.
    #[func]
    fn body(&self, player: Gd<Object>, own_view: bool, simulated_here: bool) -> VarArray {
        crate::calls::hit("GSSimWitchPeople.body");
        let mut posed = present::Posed::default();
        KEYS.with(|k| present_one(&player, own_view, simulated_here, &mut posed, k));
        crowd::answer(i64::from(!own_view), posed)
    }

    /// The footfalls of [param player] and the doors they open in [param level], heard through the client's audio. Both
    /// come from what the world already says, so offline and connected sound alike.
    #[func]
    pub(crate) fn hear(&self, mut client: Gd<Object>, player: Gd<Object>, level: Gd<Object>) {
        crate::calls::hit("GSSimWitchPeople.hear");
        KEYS.with(|k| {
            let Some(mut audio) = held::<Object>(&client, &k.audio) else {
                return;
            };
            let state = present::controller(&player).and_then(|c| present::state(&c));
            let Some(now) = state.map(|s| present::moving(&s)) else {
                return;
            };
            let at = drawn_eye(&player, k);
            let from: Vector3 = read(&client, &k.stride_from);
            let mut stride: f64 = read(&client, &k.stride);
            if from.is_finite() {
                let moved = f64::from(Vector2::new(at.x - from.x, at.z - from.z).length());
                if moved < WARP && now.grounded {
                    stride += moved;
                }
            }
            write(&mut client, &k.stride_from, at);
            let crouched = now.crouch > 0.5;
            if stride >= if crouched { STRIDE_CROUCHED } else { STRIDE } {
                stride = 0.0;
                audio.call(&k.step, &[crouched.to_variant()]);
            }
            write(&mut client, &k.stride, stride);

            // A new level (or a catch that reset this one) is a new set of doors: nothing to hear.
            let opened = element(&player.get(&k.opened));
            let mut heard = element(&client.get(&k.doors_heard));
            let on: i64 = read(&player, &k.level);
            if read::<i64>(&client, &k.doors_level) != on || opened.len() < heard.len() {
                write(&mut client, &k.doors_heard, opened.duplicate_shallow());
                write(&mut client, &k.doors_level, on);
                return;
            }
            if opened.len() == heard.len() {
                return;
            }
            let doors = element(&level.get(&k.doors));
            let base: Vector3 = read(&level, &k.position);
            for id in opened.keys_array().iter_shared() {
                if heard.contains_key(&id) {
                    continue;
                }
                heard.set(&id, true);
                let centre = doors
                    .get(&id)
                    .and_then(|d| element(&d).get("centre"))
                    .and_then(|c| c.try_to::<Vector3>().ok());
                if let Some(centre) = centre {
                    let place = base + centre + Vector3::new(0.0, 1.2, 0.0);
                    audio.call(&k.door, &[place.to_variant()]);
                }
            }
        });
    }
}

/// The figure and the crown of `player`: the script makes each once, the rest is done here.
fn present_one(
    player: &Gd<Object>,
    own_view: bool,
    simulated_here: bool,
    posed: &mut present::Posed,
    k: &Keys,
) {
    let mut player = player.clone();
    let controller = present::controller(&player);
    let Some(now) = controller
        .as_ref()
        .and_then(present::state)
        .map(|s| present::moving(&s))
    else {
        return;
    };
    let figure = held::<Node3D>(&player, &k.figure).or_else(|| {
        player.call(&k.make_figure, &[]);
        held(&player, &k.figure)
    });
    if let Some(mut figure) = figure {
        if figure.is_visible() == own_view {
            figure.set_visible(!own_view);
        }
        let at = crowd::drawn(&player, controller.as_ref(), !simulated_here);
        crowd::pose(&mut figure, at, &now, posed);
    }

    let won: bool = read(&player, &k.won);
    let mut crown = held::<Node3D>(&player, &k.crown);
    if won && crown.is_none() {
        player.call(&k.make_crown, &[]);
        crown = held(&player, &k.crown);
    }
    let crowned = won && !own_view;
    if let Some(mut crown) = crown
        && crown.is_visible() != crowned
    {
        crown.set_visible(crowned);
    }
}

/// Everybody else's beam, from their eye along their look. The crowd hears of a change only; the lit ones move together.
fn beams(
    everybody: &[(Variant, Gd<Object>)],
    player: &Gd<Object>,
    level: i64,
    crowd: &mut Gd<Object>,
    k: &Keys,
) {
    let known = element(&crowd.get(&k.lit));
    let mut keys = VarArray::new();
    let mut origins = PackedVector3Array::new();
    let mut aims = PackedVector3Array::new();
    for (key, other) in everybody {
        let lit = other != player
            && read::<bool>(other, &k.flashlight)
            && read::<i64>(other, &k.level) == level;
        let was = known.get(key).and_then(|v| v.try_to::<bool>().ok());
        if !lit && was == Some(false) {
            continue;
        }
        let (eye, look) = sight(other, k);
        if was != Some(lit) {
            // Placed first: the click and a new beam both ask where the player stands.
            crowd.call(
                &k.place,
                &[key.clone(), eye.to_variant(), look.to_variant()],
            );
            crowd.call(&k.set_lit, &[key.clone(), lit.to_variant()]);
        }
        if lit {
            keys.push(key);
            origins.push(eye);
            aims.push(look);
        }
    }
    if !keys.is_empty() {
        let ids: PackedInt64Array = crowd
            .call(&k.beam_ids, &[keys.to_variant()])
            .try_to()
            .unwrap_or_default();
        if ids.len() == keys.len() {
            crowd.call(
                &k.place_beams,
                &[ids.to_variant(), origins.to_variant(), aims.to_variant()],
            );
        } else {
            // A crowd that places its own beams.
            for (i, key) in keys.iter_shared().enumerate() {
                crowd.call(
                    &k.place,
                    &[key, origins[i].to_variant(), aims[i].to_variant()],
                );
            }
        }
    }
    let made = element(&crowd.get(&k.beams));
    if made
        .keys_array()
        .iter_shared()
        .any(|key| !everybody.iter().any(|(k, _)| *k == key))
    {
        let here: VarArray = everybody.iter().map(|(key, _)| key.clone()).collect();
        crowd.call(&k.retain, &[here.to_variant()]);
    }
}

/// `LmPlayer.eye_position` and `look_direction`.
fn sight(player: &Gd<Object>, k: &Keys) -> (Vector3, Vector3) {
    let own = PLAYERS.own(player);
    let now = present::controller(player)
        .and_then(|c| present::state(&c))
        .map(|s| present::moving(&s));
    let asked = |name: &StringName| {
        player
            .clone()
            .call(name, &[])
            .try_to::<Vector3>()
            .unwrap_or_default()
    };
    let Some(now) = now else {
        return (Vector3::ZERO, Vector3::FORWARD);
    };
    let eye = if own & EYE_POSITION != 0 {
        asked(&k.eye_position)
    } else {
        now.position + eye_height(now.crouch)
    };
    let look = if own & LOOK_DIRECTION != 0 {
        asked(&k.look_direction)
    } else {
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        let turn = Vector3::new(
            now.pitch.to_radians() as f32,
            now.yaw.to_radians() as f32,
            0.0,
        );
        -Basis::from_euler(EulerOrder::YXZ, turn).col_c()
    };
    (eye, look)
}

/// `LmPlayer.drawn_eye_position`: the controller's own drawn state, asked once a frame for one player.
fn drawn_eye(player: &Gd<Object>, k: &Keys) -> Vector3 {
    let Some(mut controller) = present::controller(player) else {
        return Vector3::ZERO;
    };
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    let drawn = crate::player_controller::controller_draw::render_state(controller);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    let drawn = controller.call(&k.render_state, &[]);
    drawn
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
        .map_or(Vector3::ZERO, |s| {
            let drawn = present::moving(&s);
            drawn.position + eye_height(drawn.crouch)
        })
}

#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
fn eye_height(crouch: f64) -> Vector3 {
    let scale = if crouch > 0.5 { CROUCHED } else { 1.0 };
    Vector3::new(0.0, (EYE_HEIGHT * scale) as f32, 0.0)
}
