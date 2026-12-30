//! `GSSimPlaylotHeld`: what Playlot carries or counts down each tick: the players a beam holds, the smoke and fire a
//! grenade left, and the armed NPCs as the crowd wants them.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsBody3D};
use godot::prelude::*;

use super::{number, object, rows, state_of};
use crate::names::{alive, names, read, read_array, read_dict, write};

names!(Keys {
    _blockers,
    _holds,
    _regions,
    aim_direction,
    eye_position,
    max_speed,
    npc,
    position,
    release,
    remove_sight_blocker,
    riding,
    senses,
    stiffness,
    velocity,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Stateless, so a script called from here may call back.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotHeld {}

#[godot_api]
impl GSSimPlaylotHeld {
    /// Carries every player `beam` holds toward the point in front of their holder. One whose holder or self is gone,
    /// or whose holder rides, is let go of.
    #[func]
    fn carry(&self, mut beam: Gd<Object>, players: AnyDictionary, step: f64) {
        crate::calls::hit("GSSimPlaylotHeld.carry");
        if step <= 0.0 {
            return;
        }
        KEYS.with(|k| {
            let holds = read_dict(&beam, &k._holds);
            if holds.is_empty() {
                return;
            }
            let stiffness = read::<f64>(&beam, &k.stiffness) as real;
            let fastest = read::<f64>(&beam, &k.max_speed) as real;
            for (holder_id, hold) in rows(&holds) {
                let Ok(mut hold) = hold.try_to::<VarDictionary>() else {
                    continue;
                };
                let holder = players.get(&holder_id).as_ref().and_then(object);
                let target = hold
                    .get("target")
                    .and_then(|id| players.get(&id))
                    .as_ref()
                    .and_then(object)
                    .and_then(|target| target.try_cast::<PhysicsBody3D>().ok());
                let pair = holder
                    .filter(|holder| !read::<bool>(holder, &k.riding))
                    .zip(target);
                let Some((mut holder, mut target)) = pair else {
                    let with = [players.to_variant(), holder_id, false.to_variant()];
                    beam.call(&k.release, &with);
                    continue;
                };
                let distance = hold.get("distance").as_ref().and_then(number);
                let goal = point(&mut holder, &k.eye_position)
                    + point(&mut holder, &k.aim_direction) * distance.unwrap_or(0.0) as real;
                let Some(mut state) = state_of(&target.clone().upcast()) else {
                    continue;
                };
                let feet = read::<Vector3>(&state, &k.position);
                let centre =
                    feet + (point(&mut target.clone().upcast(), &k.eye_position) - feet) * 0.5;
                let push = ((goal - centre) * stiffness).limit_length(Some(fastest)) * step as real;
                let before = target.get_global_position();
                if target.is_inside_tree() {
                    target.move_and_collide(push);
                } else {
                    target.set_global_position(before + push);
                }
                let after = target.get_global_position();
                let velocity = (after - before) / step as real;
                hold.set("velocity", velocity);
                write(&mut state, &k.position, after);
                write(&mut state, &k.velocity, velocity);
            }
        });
    }

    /// Counts down the smoke clouds (`_blockers`) and fires (`_regions`) of `grenades`; a cloud that ends no longer
    /// blocks the senses' sight.
    #[func]
    fn age_zones(&self, grenades: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimPlaylotHeld.age_zones");
        KEYS.with(|k| {
            for ended in age(&read_array(&grenades, &k._blockers), delta) {
                if let Some(mut senses) = alive::<Object>(&grenades, &k.senses) {
                    let id = ended.get("id").unwrap_or_default();
                    senses.call(&k.remove_sight_blocker, &[id]);
                }
            }
            age(&read_array(&grenades, &k._regions), delta);
        });
    }

    /// Refills `into` with the `npc` of each live entity of `armed`.
    #[func]
    fn fill_npcs(&self, armed: AnyArray, into: AnyArray) {
        crate::calls::hit("GSSimPlaylotHeld.fill_npcs");
        KEYS.with(|k| {
            let list = into.to_variant();
            list.call("clear", &[]);
            for entity in armed.iter_shared() {
                let npc = object(&entity)
                    .filter(|entity| entity.clone().try_cast::<Node3D>().is_ok())
                    .and_then(|entity| alive::<Object>(&entity, &k.npc));
                if let Some(npc) = npc {
                    list.call("append", &[npc.to_variant()]);
                }
            }
        });
    }
}

fn point(of: &mut Gd<Object>, method: &StringName) -> Vector3 {
    of.call(method, &[]).try_to().unwrap_or(Vector3::ZERO)
}

/// Takes `delta` off each row's `left`; the rows that ran out are removed and answered, last first.
fn age(list: &AnyArray, delta: f64) -> Vec<VarDictionary> {
    let mut ended = Vec::new();
    for at in (0..list.len()).rev() {
        let Some(mut row) = list
            .get(at)
            .and_then(|row| row.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let left = row.get("left").as_ref().and_then(number).unwrap_or(0.0) - delta;
        row.set("left", left);
        if left <= 0.0 {
            list.to_variant()
                .call("remove_at", &[(at as i64).to_variant()]);
            ended.push(row);
        }
    }
    ended
}
