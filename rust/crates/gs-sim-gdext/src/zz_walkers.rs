//! `GSSimZzWalkers`: Zombie Zone's walkers against the loose toys of the map and the loot crates: who pushes, who a fast
//! barrel may run into, and which crates moved. A gather per call; the toy box and the damage stay with their owners.

use crate::names::{held, names, read};
use crate::zz_survivor::is_alive;
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;

/// `ZzPlayer.BODY_RADIUS` and `BODY_HEIGHT` of a survivor without tunables.
const RADIUS: f64 = 0.35;
const HEIGHT: f64 = 1.8;
/// A zombie as it pushes a crate, and the speed squared below which it does not.
const ZOMBIE_RADIUS: f64 = 0.34;
const ZOMBIE_HEIGHT: f64 = 1.7;
const ZOMBIE_STILL: f32 = 0.04;
/// A zombie as a barrel finds it.
const HIT_RADIUS: f64 = 0.4;
/// A crate turning faster than this (squared) is told though it has not changed place.
const TURNING: f32 = 0.01;

names!(Keys {
    // A survivor.
    controller,
    watching,
    state,
    tunables,
    velocity,
    radius,
    stand_height,
    crouch_height,
    // A zombie.
    alive,
    node,
    // A toy.
    body,
    def,
});

/// The people of one push: the four lists `GSPropBodyBox.push_all` takes.
#[derive(Default)]
struct Rows {
    feet: Vec<Vector3>,
    velocities: Vec<Vector3>,
    radii: Vec<f64>,
    heights: Vec<f64>,
}

impl Rows {
    fn add(&mut self, feet: Vector3, velocity: Vector3, radius: f64, height: f64) {
        self.feet.push(feet);
        self.velocities.push(velocity);
        self.radii.push(radius);
        self.heights.push(height);
    }

    fn push(self, mut toys: Gd<Object>) {
        if self.feet.is_empty() {
            return;
        }
        crate::toy_box::push_all(
            &mut toys,
            &PackedVector3Array::from(self.feet),
            &PackedVector3Array::from(self.velocities),
            &PackedFloat64Array::from(self.radii),
            &PackedFloat64Array::from(self.heights),
        );
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzWalkers {
    k: Keys,
}

#[godot_api]
impl GSSimZzWalkers {
    #[constant]
    const API: i64 = 1;

    /// Every survivor who is alive and playing against `toys` (a `GSPropBodyBox`).
    #[func]
    pub(crate) fn push_survivors(&self, players: AnyDictionary, toys: Gd<Object>) {
        crate::calls::hit("GSSimZzWalkers.push_survivors");
        let k = &self.k;
        let mut rows = Rows::default();
        for (_, controller) in self.playing(&players) {
            let Some(state) = held::<Object>(&controller, &k.state) else {
                continue;
            };
            let (radius, height) = match held::<Object>(&controller, &k.tunables) {
                Some(tunables) => {
                    let stand: f64 = read(&tunables, &k.stand_height);
                    let crouch: f64 = read(&tunables, &k.crouch_height);
                    let down: f64 = crate::fps_state::read(&state, "crouch_fraction");
                    (read(&tunables, &k.radius), stand + (crouch - stand) * down)
                }
                None => (RADIUS, HEIGHT),
            };
            rows.add(
                crate::fps_state::read(&state, "position"),
                crate::fps_state::read(&state, "velocity"),
                radius,
                height,
            );
        }
        rows.push(toys);
    }

    /// Every living zombie on the move of `npcs` (`GSNpcInstance`) against `toys`.
    #[func]
    pub(crate) fn push_zombies(&self, npcs: AnyArray, toys: Gd<Object>) {
        crate::calls::hit("GSSimZzWalkers.push_zombies");
        let mut rows = Rows::default();
        for (_, node) in self.living(&npcs) {
            let Ok(velocity) = node.get(&self.k.velocity).try_to::<Vector3>() else {
                continue;
            };
            if velocity.length_squared() >= ZOMBIE_STILL {
                rows.add(
                    node.get_global_position(),
                    velocity,
                    ZOMBIE_RADIUS,
                    ZOMBIE_HEIGHT,
                );
            }
        }
        rows.push(toys);
    }

    /// Whether any of `toys` (`GSPropBody`) goes at `floor_speed` or faster.
    #[func]
    pub(crate) fn any_fast(&self, toys: AnyArray, floor_speed: f64) -> bool {
        crate::calls::hit("GSSimZzWalkers.any_fast");
        toys.iter_shared()
            .filter_map(|toy| self.moving_part(&toy))
            .any(|body| {
                f64::from(body.get_linear_velocity().length_squared()) >= floor_speed * floor_speed
            })
    }

    /// The survivors a barrel may run into, as `GSPropRolling.scan` takes them, by player id.
    #[func]
    pub(crate) fn survivor_victims(&self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimZzWalkers.survivor_victims");
        let mut out = VarArray::new();
        for (id, controller) in self.playing(&players) {
            let Some(state) = held::<Object>(&controller, &self.k.state) else {
                continue;
            };
            let mut row = VarDictionary::new();
            row.set("id", &id);
            row.set(
                "position",
                crate::fps_state::read::<Vector3>(&state, "position"),
            );
            out.push(&row.to_variant());
        }
        out
    }

    /// The same of the living zombies; the id is the `GSNpcInstance` itself.
    #[func]
    pub(crate) fn zombie_victims(&self, npcs: AnyArray) -> VarArray {
        crate::calls::hit("GSSimZzWalkers.zombie_victims");
        let mut out = VarArray::new();
        for (npc, node) in self.living(&npcs) {
            let mut row = VarDictionary::new();
            row.set("id", &npc);
            row.set("position", node.get_global_position());
            row.set("radius", HIT_RADIUS);
            row.set("height", HEIGHT);
            out.push(&row.to_variant());
        }
        out
    }

    /// The crates of `toys` (loot id -> `GSPropBody`) that moved over `epsilon`, turn, or were never `sent`: the new
    /// place goes into the loot's `entries` and the id into `pending`.
    #[func]
    pub(crate) fn note_moved(
        &self,
        toys: AnyDictionary,
        entries: AnyDictionary,
        sent: AnyDictionary,
        mut pending: VarDictionary,
        epsilon: f64,
    ) {
        crate::calls::hit("GSSimZzWalkers.note_moved");
        for (id, toy) in toys.iter_shared() {
            let Some(body) = self.moving_part(&toy) else {
                continue;
            };
            let Some(mut entry) = entries
                .get(&id)
                .and_then(|entry| entry.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let at = body.get_global_position() - Vector3::new(0.0, self.half_height(&toy), 0.0);
            let was = entry
                .get("at")
                .and_then(|at| at.try_to::<Vector3>().ok())
                .unwrap_or_default();
            if f64::from(was.distance_to(at)) > epsilon
                || !sent.contains_key(&id)
                || body.get_angular_velocity().length_squared() > TURNING
            {
                entry.set("at", at);
                pending.set(&id, true);
            }
        }
    }

    /// `[id, place, rotation]` of every crate in `pending`, which is emptied into `sent`.
    #[func]
    pub(crate) fn take_moved(
        &self,
        toys: AnyDictionary,
        entries: AnyDictionary,
        mut sent: VarDictionary,
        mut pending: VarDictionary,
    ) -> VarArray {
        crate::calls::hit("GSSimZzWalkers.take_moved");
        let mut out = VarArray::new();
        for id in pending.keys_array().iter_shared() {
            let Some(body) = toys.get(&id).and_then(|toy| self.moving_part(&toy)) else {
                continue;
            };
            let at = entries
                .get(&id)
                .and_then(|entry| entry.try_to::<AnyDictionary>().ok())
                .and_then(|entry| entry.get("at"))
                .and_then(|at| at.try_to::<Vector3>().ok())
                .unwrap_or_else(|| body.get_global_position());
            let turn = body.get_global_basis().orthonormalized().get_quaternion();
            let mut row = VarArray::new();
            row.push(&id);
            row.push(&at.to_variant());
            row.push(&turn.to_variant());
            out.push(&row.to_variant());
            sent.set(&id, true);
        }
        pending.clear();
        out
    }
}

impl GSSimZzWalkers {
    /// The id and the controller of each survivor alive and not watching.
    fn playing(&self, players: &AnyDictionary) -> Vec<(Variant, Gd<Object>)> {
        players
            .iter_shared()
            .filter_map(|(id, player)| {
                let player: Gd<Object> = player.try_to().ok()?;
                if !is_alive(&player) || read(&player, &self.k.watching) {
                    return None;
                }
                Some((id, held(&player, &self.k.controller)?))
            })
            .collect()
    }

    /// `GSNpcInstance.is_alive`: alive, with a node not yet freed. Each with that node.
    fn living(&self, npcs: &AnyArray) -> Vec<(Variant, Gd<Node3D>)> {
        npcs.iter_shared()
            .filter_map(|npc| {
                let object: Gd<Object> = npc.try_to().ok()?;
                if !read::<bool>(&object, &self.k.alive) {
                    return None;
                }
                Some((npc, held(&object, &self.k.node)?))
            })
            .collect()
    }

    /// The rigid body of a toy, or `None` for a freed one or one without.
    fn moving_part(&self, toy: &Variant) -> Option<Gd<RigidBody3D>> {
        held(&toy.try_to::<Gd<Object>>().ok()?, &self.k.body)
    }

    fn half_height(&self, toy: &Variant) -> f32 {
        let size = toy
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|toy| toy.get(&self.k.def).try_to::<AnyDictionary>().ok())
            .and_then(|def| def.get("size"))
            .and_then(|size| size.try_to::<Vector3>().ok());
        (f64::from(size.unwrap_or_default().y) * 0.5) as f32
    }
}
