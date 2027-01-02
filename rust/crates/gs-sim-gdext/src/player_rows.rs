//! `GSSimPlayerRows`: the rows a game's tick wants of its player scripts, gathered in one call a tick.
//!
//! Who walks into the toys (Buses from Hell, Hide and Seek), which buses take a turn and whom one can hit (Buses from
//! Hell), and who is judged by the seek (Hide and Seek). A player whose script is not the game's own is asked through
//! its methods, so a mod's `eye_position`, `aim_direction`, `is_alive` or `hull_height` still answers.

use crate::names::{held, names, read};
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::classes::Script;
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;

names!(Keys {
    script,
    controller,
    state,
    tunables,
    health,
    alive,
    riding,
    watching,
    caught,
    pitch,
    radius,
    stand_height,
    crouch_height,
    node,
    marked,
    is_alive,
    eye_position,
    aim_direction,
    hull_height,
});

/// A body with no tunables of its own.
const RADIUS: f64 = 0.35;
const HEIGHT: f64 = 1.8;

/// `HsPlayer.EYE_HEIGHT`, and `BODY_CROUCH - 0.15`: where the eyes are standing and crouched.
const EYES: f64 = 1.6;
const EYES_LOW: f64 = 0.8;

/// The rows of one tick; holds nothing between calls but the names.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlayerRows {
    keys: Keys,
}

#[godot_api]
impl GSSimPlayerRows {
    /// Who walks into the toys: feet, velocities, radii and heights, and the feet of those whose motor mode is
    /// [param ground] (-1: nobody's). [param ducks]: a crouch lowers the hull. The dead, the riding and the watching are left out.
    #[func]
    pub(crate) fn walkers(
        &self,
        players: AnyDictionary,
        stock: Option<Gd<Script>>,
        ground: i64,
        ducks: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimPlayerRows.walkers");
        let k = &self.keys;
        let mut feet = PackedVector3Array::new();
        let mut velocities = PackedVector3Array::new();
        let mut radii = PackedFloat64Array::new();
        let mut heights = PackedFloat64Array::new();
        let mut standing = PackedVector3Array::new();
        for (_, who) in players.iter_shared() {
            let Ok(who) = who.try_to::<Gd<Object>>() else {
                continue;
            };
            let own = self.own(&who, &stock);
            if read::<bool>(&who, &k.riding)
                || read::<bool>(&who, &k.watching)
                || !self.lives(&who, own)
            {
                continue;
            }
            let Some(controller) = held::<Object>(&who, &k.controller) else {
                continue;
            };
            let Some(state) = held::<Object>(&controller, &k.state) else {
                continue;
            };
            let at = crate::fps_state::read::<Vector3>(&state, "position");
            let (radius, height) =
                held::<Object>(&controller, &k.tunables).map_or((RADIUS, HEIGHT), |tunables| {
                    let stand = read::<f64>(&tunables, &k.stand_height);
                    let low = read::<f64>(&tunables, &k.crouch_height);
                    let crouch = if ducks {
                        crate::fps_state::read::<f64>(&state, "crouch_fraction")
                    } else {
                        0.0
                    };
                    (read(&tunables, &k.radius), stand + (low - stand) * crouch)
                });
            feet.push(at);
            velocities.push(crate::fps_state::read::<Vector3>(&state, "velocity"));
            radii.push(radius);
            heights.push(self.asked(&who, own, &k.hull_height).unwrap_or(height));
            if crate::fps_state::read::<i64>(&state, "mode") == ground {
                standing.push(at);
            }
        }
        varray![&feet, &velocities, &radii, &heights, &standing]
    }

    /// The living buses of [param ids] in their order: the instances, their bodies and their speeds.
    #[func]
    fn buses(&self, buses: AnyDictionary, ids: AnyArray) -> VarArray {
        crate::calls::hit("GSSimPlayerRows.buses");
        let k = &self.keys;
        let mut found = VarArray::new();
        let mut bodies = VarArray::new();
        let mut speeds = PackedFloat64Array::new();
        for id in ids.iter_shared() {
            let Some(bus) = buses
                .get(&id)
                .and_then(|bus| bus.try_to::<Gd<Object>>().ok())
            else {
                continue;
            };
            if !read::<bool>(&bus, &k.alive) {
                continue;
            }
            let Some(body) = held::<RigidBody3D>(&bus, &k.node) else {
                continue;
            };
            found.push(&bus.to_variant());
            speeds.push(f64::from(body.get_linear_velocity().length()));
            bodies.push(&body.to_variant());
        }
        varray![&found, &bodies, &speeds]
    }

    /// Whom a bus can hit: the ids and places of the living on foot who are not on [param drivers]' side, and the first
    /// player aboard each vehicle of [param seated] (player to vehicle).
    #[func]
    fn runners(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        seated: AnyDictionary,
        drivers: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimPlayerRows.runners");
        let k = &self.keys;
        let mut ids = VarArray::new();
        let mut places = PackedVector3Array::new();
        let mut aboard = VarDictionary::new();
        for (id, who) in players.iter_shared() {
            let vehicle = whole(&seated, &id);
            if !aboard.contains_key(vehicle) {
                aboard.set(vehicle, &id);
            }
            let Ok(who) = who.try_to::<Gd<Node3D>>() else {
                continue;
            };
            let up = held::<Object>(&who, &k.health).is_some_and(|health| read(&health, &k.alive));
            if !up || read::<bool>(&who, &k.riding) || whole(&sides, &id) == drivers {
                continue;
            }
            ids.push(&id);
            places.push(who.get_global_position());
        }
        varray![&ids, &places, &aboard]
    }

    /// Everybody as the bots' sight reads them, in the players' order: feet, eyes, looks (yaw then pitch, in degrees),
    /// velocities, crouches, flags (1 alive, 2 watching, 4 caught, 8 marked), sides, the players, and each one's slot.
    /// Empty when somebody has no motor yet: the slots are the players' order, so nobody can be left out.
    #[func]
    pub(crate) fn bodies(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        stock: Option<Gd<Script>>,
    ) -> VarArray {
        crate::calls::hit("GSSimPlayerRows.bodies");
        let k = &self.keys;
        let mut feet = PackedVector3Array::new();
        let mut eyes = PackedVector3Array::new();
        let mut looks = PackedFloat64Array::new();
        let mut velocities = PackedVector3Array::new();
        let mut crouches = PackedFloat64Array::new();
        let mut flags = PackedInt32Array::new();
        let mut teams = PackedInt32Array::new();
        let mut people = VarArray::new();
        let mut slots = VarDictionary::new();
        for (slot, (id, who)) in players.iter_shared().enumerate() {
            let Some((player, state)) = self.moved(&who) else {
                return VarArray::new();
            };
            let own = self.own(&player, &stock);
            let at = crate::fps_state::read::<Vector3>(&state, "position");
            let crouch = crate::fps_state::read::<f64>(&state, "crouch_fraction");
            feet.push(at);
            eyes.push(self.eyes(&player, own, at, crouch));
            looks.push(crate::fps_state::read::<f64>(&state, "yaw"));
            looks.push(read::<f64>(&state, &k.pitch));
            velocities.push(crate::fps_state::read::<Vector3>(&state, "velocity"));
            crouches.push(crouch);
            let is = |on: bool, bit: i32| if on { bit } else { 0 };
            flags.push(
                is(self.lives(&player, own), 1)
                    | is(read(&player, &k.watching), 2)
                    | is(read(&player, &k.caught), 4)
                    | is(read(&player, &k.marked), 8),
            );
            teams.push(whole(&sides, &id) as i32);
            people.push(&who);
            slots.set(&who, slot as i64);
        }
        varray![
            &feet,
            &eyes,
            &looks,
            &velocities,
            &crouches,
            &flags,
            &teams,
            &people,
            &slots
        ]
    }

    /// The seek's two sides. Of [param hunting]: feet, eyes and aims. Of [param hiding]: the slots that can be caught
    /// (up, not watching, not caught), their feet, and whether each crouches.
    #[func]
    pub(crate) fn seek(
        &self,
        hunting: AnyArray,
        hiding: AnyArray,
        stock: Option<Gd<Script>>,
    ) -> VarArray {
        crate::calls::hit("GSSimPlayerRows.seek");
        let k = &self.keys;
        let mut feet = PackedVector3Array::new();
        let mut eyes = PackedVector3Array::new();
        let mut aims = PackedVector3Array::new();
        for who in hunting.iter_shared() {
            let Some((who, state)) = self.moved(&who) else {
                // A row all the same: the answers are places in `hunting`.
                for row in [&mut feet, &mut eyes, &mut aims] {
                    row.push(Vector3::new(0.0, f32::MIN, 0.0));
                }
                continue;
            };
            let own = self.own(&who, &stock);
            let at = crate::fps_state::read::<Vector3>(&state, "position");
            feet.push(at);
            eyes.push(self.eyes(
                &who,
                own,
                at,
                crate::fps_state::read(&state, "crouch_fraction"),
            ));
            aims.push(self.asked(&who, own, &k.aim_direction).unwrap_or_else(|| {
                aim(
                    read::<f64>(&state, &k.pitch),
                    crate::fps_state::read::<f64>(&state, "yaw"),
                )
            }));
        }

        let mut slots = PackedInt32Array::new();
        let mut at = PackedVector3Array::new();
        let mut low = PackedByteArray::new();
        for (slot, who) in hiding.iter_shared().enumerate() {
            let Some((who, state)) = self.moved(&who) else {
                continue;
            };
            let own = self.own(&who, &stock);
            if read::<bool>(&who, &k.watching)
                || read::<bool>(&who, &k.caught)
                || !self.lives(&who, own)
            {
                continue;
            }
            slots.push(slot as i32);
            at.push(crate::fps_state::read::<Vector3>(&state, "position"));
            low.push(u8::from(
                crate::fps_state::read::<f64>(&state, "crouch_fraction") > 0.5,
            ));
        }
        varray![&feet, &eyes, &aims, &slots, &at, &low]
    }
}

impl GSSimPlayerRows {
    /// Whether a player runs a script of its own rather than [param stock]; without a stock script nobody does.
    fn own(&self, who: &Gd<Object>, stock: &Option<Gd<Script>>) -> bool {
        stock.as_ref().is_some_and(|stock| {
            held::<Script>(who, &self.keys.script)
                .is_none_or(|script| script.instance_id() != stock.instance_id())
        })
    }

    /// What a player's own script answers; `None` for a stock player, or a script without the method.
    fn asked<T: FromGodot>(&self, who: &Gd<Object>, own: bool, method: &StringName) -> Option<T> {
        if !own || !who.has_method(method) {
            return None;
        }
        who.clone().call(method, &[]).try_to_relaxed::<T>().ok()
    }

    /// `is_alive()`: a player without health lives.
    fn lives(&self, who: &Gd<Object>, own: bool) -> bool {
        self.asked(who, own, &self.keys.is_alive)
            .unwrap_or_else(|| {
                held::<Object>(who, &self.keys.health)
                    .is_none_or(|health| read(&health, &self.keys.alive))
            })
    }

    /// `eye_position()` of a player whose feet are at [param at].
    fn eyes(&self, who: &Gd<Object>, own: bool, at: Vector3, crouch: f64) -> Vector3 {
        self.asked(who, own, &self.keys.eye_position)
            .unwrap_or_else(|| {
                at + Vector3::new(
                    0.0,
                    (EYES + (EYES_LOW - EYES) * crouch.max(0.0)) as f32,
                    0.0,
                )
            })
    }

    /// A player and its motor's state.
    fn moved(&self, who: &Variant) -> Option<(Gd<Object>, Gd<Object>)> {
        let who = who.try_to::<Gd<Object>>().ok()?;
        let state = held::<Object>(
            &held::<Object>(&who, &self.keys.controller)?,
            &self.keys.state,
        )?;
        Some((who, state))
    }
}

/// A dictionary's whole number for [param key]; 0 when it has none.
fn whole(of: &AnyDictionary, key: &Variant) -> i64 {
    of.get(key)
        .and_then(|n| n.try_to_relaxed::<i64>().ok())
        .unwrap_or(0)
}

/// Where somebody looks, from the motor's pitch and yaw in degrees.
fn aim(pitch: f64, yaw: f64) -> Vector3 {
    let (up, across) = pitch.to_radians().sin_cos();
    let (side, ahead) = yaw.to_radians().sin_cos();
    Vector3::new((-side * across) as f32, up as f32, (-ahead * across) as f32)
}
