//! `npc_hunter.gd`'s tick and the bodies of its machine's states. The script builds the machine once and names these as the
//! states' callables; nothing of the hunter runs in script after that.

use godot::builtin::{StringName, VarDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

use super::{brains, number};
use crate::gs_npc_ai::{character, machine, tactics};
use crate::names::{alive, held, names, read, read_array, write};
use crate::npc_steer::{godot_vec, math, wandered};
use gs_sim_npcai::steer;

type Obj = Gd<Object>;

/// How far another entity pushes a hunter aside.
const SPACING: f64 = 2.4;
const JITTER: f64 = 0.35;
const PATROL_SHARE: f64 = 0.35;
const SEARCH_SHARE: f64 = 0.7;

names!(Keys {
    alertness,
    apply,
    base_character = "_base_character",
    blackboard,
    brain,
    character,
    context,
    delta,
    entities,
    entries = "_entries",
    game,
    heading = "_heading",
    last_seen,
    machine,
    memory_time,
    now,
    npc,
    npc_skill,
    revision,
    seed,
    sight_scale,
    skill_revision = "_skill_revision",
    speed = "_speed",
    stand_off = "_stand_off",
    target_since,
    tick_index,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The stock `_entity_tick`.
pub(super) fn tick(entity: &mut Obj, delta: f64) {
    KEYS.with(|k| {
        let (Some(mut context), Some(machine)) = (
            held::<RefCounted>(entity, &k.context),
            held::<RefCounted>(entity, &k.machine),
        ) else {
            return;
        };
        write(&mut context, &k.delta, delta);
        let now = read::<f64>(&context, &k.now) + delta;
        write(&mut context, &k.now, now);
        let index = read::<i64>(&context, &k.tick_index) + 1;
        write(&mut context, &k.tick_index, index);
        refresh(entity, k);
        machine::step(machine, &context);
    });
}

/// The character in force, worked out again only when the server's skill changed.
fn refresh(entity: &mut Obj, k: &Keys) {
    let skill = alive::<Object>(entity, &k.game)
        .and_then(|game| held::<Object>(&game, &k.npc_skill));
    let revision = skill.as_ref().map_or(0, |skill| read::<i64>(skill, &k.revision));
    if revision == read::<i64>(entity, &k.skill_revision)
        && held::<Object>(entity, &k.character).is_some()
    {
        return;
    }
    write(entity, &k.skill_revision, revision);
    let base = entity.get(&k.base_character);
    let character = match skill {
        Some(mut skill) => skill.call(&k.apply, &[base]),
        None => base,
    };
    write(entity, &k.character, character.clone());
    if let Some(mut context) = held::<Object>(entity, &k.context) {
        write(&mut context, &k.character, character);
    }
    // How far this one sees; gs-npc's senses read it per NPC.
    if let (Some(mut npc), Some(who)) = (
        held::<Object>(entity, &k.npc),
        held::<Object>(entity, &k.character),
    ) {
        write(&mut npc, &k.sight_scale, read::<f64>(&who, &k.alertness));
    }
}

/// The hunter a state's context is for.
fn hunter(context: &Obj, k: &Keys) -> Option<Gd<Node3D>> {
    alive::<Node3D>(context, &k.brain)
}

fn flat(from: Vector3, to: Vector3) -> Vector3 {
    let to = to - from;
    Vector3::new(to.x, 0.0, to.z)
}

/// Wandered, not re-rolled: a heading drawn afresh every tick averages to standing still.
fn patrol(node: &Gd<Node3D>, context: &Obj, k: &Keys) {
    let mut entity = node.clone().upcast::<Object>();
    let heading: Vector3 = read(&entity, &k.heading);
    let seed = held::<Object>(&entity, &k.npc).map_or(0, |npc| read::<i64>(&npc, &k.seed));
    let step = (read::<f64>(context, &k.now) * 3.0) as i64;
    let angle = f64::from(heading.z).atan2(f64::from(heading.x));
    let toward = steer::angle_to_direction(wandered(angle, JITTER, seed.wrapping_add(step)));
    let heading = Vector3::new(toward.x, 0.0, toward.z);
    write(&mut entity, &k.heading, heading);
    // Slower than a chase, so it can be crept up on and outrun.
    let speed = read::<f64>(&entity, &k.speed) * PATROL_SHARE;
    brains::drive_entity(&mut entity, heading, speed, read(context, &k.delta));
}

/// The machine's callables. The entity holds the object: a `Callable` does not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotHunter {}

#[godot_api]
impl GSSimPlaylotHunter {
    /// The first character, before the machine starts.
    #[func]
    fn refresh_character(&self, mut entity: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotHunter.refresh_character");
        KEYS.with(|k| refresh(&mut entity, k));
    }

    #[func]
    fn patrol(&self, context: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotHunter.patrol");
        KEYS.with(|k| {
            if let Some(node) = hunter(&context, k) {
                patrol(&node, &context, k);
            }
        });
    }

    /// Turns to look, without moving, while the reaction time runs.
    #[func]
    fn turn_toward(&self, context: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotHunter.turn_toward");
        KEYS.with(|k| {
            let Some(node) = hunter(&context, k) else {
                return;
            };
            let mut entity = node.clone().upcast::<Object>();
            let Some(target) = brains::target_entity(&mut entity) else {
                return;
            };
            let to = flat(node.get_global_position(), target.get_global_position());
            if to == Vector3::ZERO {
                return;
            }
            brains::look_entity(&mut entity, to);
            brains::drive_entity(&mut entity, Vector3::ZERO, 0.0, read(&context, &k.delta));
        });
    }

    /// At the target, spaced from the other entities: a pack on one player climbs itself otherwise.
    #[func]
    fn chase(&self, context: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotHunter.chase");
        KEYS.with(|k| {
            let Some(node) = hunter(&context, k) else {
                return;
            };
            let mut entity = node.clone().upcast::<Object>();
            let Some(target) = brains::target_entity(&mut entity) else {
                return;
            };
            let here = node.get_global_position();
            let to = flat(here, target.get_global_position());
            // Stops just short: a rigid body pressing on a player every tick pushes them round the map.
            if f64::from(to.length()) < read::<f64>(&entity, &k.stand_off) {
                brains::look_entity(&mut entity, to);
                return;
            }
            let Some(game) = alive::<Object>(&entity, &k.game) else {
                return;
            };
            let near = crate::playlot::near(&read_array(&game, &k.entities), &node, SPACING);
            let aside = node.get_global_basis().col_a();
            let apart =
                steer::separate(math(here), near.into_iter().map(math), SPACING, math(aside));
            let wanted = godot_vec(steer::spaced(math(here), math(here + to), apart));
            if f64::from(wanted.length()) < 0.001 {
                return;
            }
            let speed: f64 = read(&entity, &k.speed);
            brains::drive_entity(&mut entity, wanted, speed, read(&context, &k.delta));
        });
    }

    /// Toward where they were last seen, then a patrol.
    #[func]
    fn search(&self, context: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotHunter.search");
        KEYS.with(|k| {
            let Some(node) = hunter(&context, k) else {
                return;
            };
            let mut entity = node.clone().upcast::<Object>();
            let last = held::<Object>(&entity, &k.blackboard)
                .and_then(|board| tactics::board_get(&board, &k.last_seen, read(&context, &k.now)))
                .and_then(|at| at.try_to::<Vector3>().ok());
            if let Some(last) = last {
                let to = flat(node.get_global_position(), last);
                if f64::from(to.length()) > 1.0 {
                    let speed = read::<f64>(&entity, &k.speed) * SEARCH_SHARE;
                    brains::drive_entity(&mut entity, to, speed, read(&context, &k.delta));
                    return;
                }
            }
            patrol(&node, &context, k);
        });
    }

    /// Whether it has a target, remembering where for as long as its character remembers.
    #[func]
    fn sees_somebody(&self, context: Gd<Object>) -> bool {
        crate::calls::hit("GSSimPlaylotHunter.sees_somebody");
        KEYS.with(|k| {
            let Some(node) = hunter(&context, k) else {
                return false;
            };
            let mut entity = node.upcast::<Object>();
            let Some(target) = brains::target_entity(&mut entity) else {
                return false;
            };
            let memory = held::<Object>(&entity, &k.character)
                .and_then(|who| number(&who.get(&k.memory_time)))
                .unwrap_or(0.0);
            // A memory of nothing is skipped: a lifetime of 0 is "for ever".
            if memory > 0.0
                && let Some(board) = held::<Object>(&entity, &k.blackboard)
            {
                let now: f64 = read(&context, &k.now);
                let mut entry = VarDictionary::new();
                entry.set("value", target.get_global_position());
                entry.set("expires_at", now + memory);
                entry.set("written_at", now);
                let mut entries = read::<VarDictionary>(&board, &k.entries);
                entries.set(&k.last_seen, &entry);
            }
            true
        })
    }

    #[func]
    fn lost(&self, context: Gd<Object>) -> bool {
        crate::calls::hit("GSSimPlaylotHunter.lost");
        KEYS.with(|k| {
            hunter(&context, k)
                .is_none_or(|node| brains::target_entity(&mut node.upcast()).is_none())
        })
    }

    /// Whether its reaction time has passed since it committed. `target_since`, not `engaged_at`: that one is refreshed on
    /// every pass that sees the target, so a reaction measured from it never ends.
    #[func]
    fn reacted(&self, context: Gd<Object>) -> bool {
        crate::calls::hit("GSSimPlaylotHunter.reacted");
        KEYS.with(|k| {
            let Some(node) = hunter(&context, k) else {
                return true;
            };
            let (Some(who), Some(npc)) = (
                held::<Object>(&node, &k.character),
                held::<Object>(&node, &k.npc),
            ) else {
                return true;
            };
            character::has_reacted(
                &who,
                read(&npc, &k.target_since),
                read(&context, &k.now),
            )
        })
    }
}
