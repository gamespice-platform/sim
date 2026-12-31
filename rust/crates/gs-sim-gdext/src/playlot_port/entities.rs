//! `GSSimPlaylotEntities`: `PlaylotTick._tick_entities` and the armed NPCs' shared look. Entities are aged and held ones
//! left alone here; a script is called only for a class that has the hook.
//!
//! Every method takes `&self` and holds no borrow, so a hook may call back in.

use std::cell::Cell;

use godot::builtin::{AnyArray, VarArray};
use godot::classes::Node3D;
use godot::prelude::*;

use super::{brains, object, soldier};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

static ENTITY: Stock = Stock::new(
    "playlot_entity.gd",
    &["entity_tick", "_entity_tick", "row_to_sense"],
);
const WHOLE: u32 = 1;
const TICK: u32 = 2;
const ROW: u32 = 4;

/// The armed NPC's own answers, over the entity's.
static SOLDIER: Stock = Stock::new("npc_soldier.gd", &["row_to_sense", "_senses_now"]);
const SOLDIER_ROW: u32 = 1;
const SOLDIER_CLOCK: u32 = 2;

names!(Keys {
    age,
    append,
    brain,
    dead = "_dead",
    entity_tick,
    hook = "_entity_tick",
    held_by,
    instance,
    npc,
    row_to_sense,
    senses_now = "_senses_now",
    sensed_at = "_sensed_at",
    targeted = "_targeted",
    ticking = "_ticking",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSPropInstance.is_held` of the entity's prop.
fn is_held(entity: &Gd<Object>, k: &Keys) -> bool {
    held::<Object>(entity, &k.instance)
        .is_some_and(|prop| !read::<StringName>(&prop, &k.held_by).is_empty())
}

/// One entity's tick: a held one only ages. A held entity is furniture; one that kept walking would fight the physics
/// gun's spring.
fn tick_one(mut entity: Gd<Object>, delta: f64, own: u32, at: &Cell<Option<i64>>, k: &Keys) {
    let age: f64 = read(&entity, &k.age);
    write(&mut entity, &k.age, age + delta);
    if own & TICK == 0 || is_held(&entity, k) {
        return;
    }
    write(&mut entity, &k.ticking, true);
    write(&mut entity, &k.targeted, false);
    if soldier::stock_tick(&entity) {
        soldier::tick(entity.clone(), delta, at);
    } else if !brains::stock_tick(&entity, delta) {
        entity.call(&k.hook, &[delta.to_variant()]);
    }
    if entity.is_instance_valid() {
        write(&mut entity, &k.ticking, false);
    }
}

/// An armed NPC's senses row when it may look at `now` with everybody else, marked as looked for at `tick`.
fn soldier_row(mut entity: Gd<Object>, now: f64, tick: i64, k: &Keys) -> Option<Gd<Object>> {
    if read::<bool>(&entity, &k.dead)
        || held::<Object>(&entity, &k.brain).is_none()
        || is_held(&entity, k)
    {
        return None;
    }
    let row = held::<Object>(&entity, &k.npc)?;
    if SOLDIER.own(&entity) & SOLDIER_CLOCK != 0 {
        let clock: f64 = entity.call(&k.senses_now, &[]).try_to().unwrap_or(f64::NAN);
        #[allow(clippy::float_cmp)] // the same clock, or another
        if clock != now {
            return None;
        }
    }
    write(&mut entity, &k.sensed_at, tick);
    Some(row)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotEntities {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPlaylotEntities {
    /// Every live entity's tick. The list is copied first: an entity may remove itself from it.
    #[func]
    pub(crate) fn tick(&self, entities: AnyArray, delta: f64) {
        crate::calls::hit("GSSimPlaylotEntities.tick");
        let list: VarArray = entities.iter_shared().collect();
        // The game's tick is the same for every entity of the pass.
        let at = Cell::new(None);
        KEYS.with(|k| {
            for row in list.iter_shared() {
                // Read as its turn comes: an earlier entity may have freed it.
                let Some(mut entity) = object(&row) else {
                    continue;
                };
                let own = ENTITY.own(&entity);
                if own & WHOLE != 0 {
                    entity.call(&k.entity_tick, &[delta.to_variant()]);
                } else {
                    tick_one(entity, delta, own, &at, k);
                }
            }
        });
    }

    /// `PlaylotEntity.entity_tick`, for a script that calls it itself.
    #[func]
    fn tick_entity(&self, entity: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimPlaylotEntities.tick_entity");
        let own = ENTITY.own(&entity);
        let at = Cell::new(None);
        KEYS.with(|k| tick_one(entity, delta, own, &at, k));
    }

    /// A wanderer's, chaser's or spinner's `_entity_tick`, for a script that calls it itself.
    #[func]
    fn brain_tick(&self, entity: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimPlaylotEntities.brain_tick");
        brains::tick(entity, delta);
    }

    /// The wanderer's `_reconsider`, for a script that calls it itself.
    #[func]
    fn wanderer_reconsider(&self, mut entity: Gd<Object>, speed: f64) {
        crate::calls::hit("GSSimPlaylotEntities.wanderer_reconsider");
        brains::reconsider(&mut entity, speed);
    }

    /// The wanderer's `_random_heading`.
    #[func]
    fn wanderer_heading(&self, entity: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimPlaylotEntities.wanderer_heading");
        brains::stock_heading(&entity)
    }

    /// `PlaylotEntity.target`.
    #[func]
    fn target_of(&self, mut entity: Gd<Object>) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimPlaylotEntities.target_of");
        brains::stock_target(&mut entity)
    }

    /// `PlaylotEntity.is_on_ground`.
    #[func]
    fn on_ground(&self, entity: Gd<Object>, reach: f64) -> bool {
        crate::calls::hit("GSSimPlaylotEntities.on_ground");
        brains::stock_on_ground(&entity, reach)
    }

    /// `PlaylotEntity.hop`.
    #[func]
    fn hop(&self, mut entity: Gd<Object>, speed: f64) -> bool {
        crate::calls::hit("GSSimPlaylotEntities.hop");
        brains::stock_hop(&mut entity, speed)
    }

    /// The armed NPC's `take_damage`, for a script that calls it itself.
    #[func]
    fn soldier_damage(&self, entity: Gd<Object>, amount: f64, by: StringName) {
        crate::calls::hit("GSSimPlaylotEntities.soldier_damage");
        soldier::take_damage(entity, amount, &by);
    }

    /// The armed NPC's `_entity_tick`, for a script that calls it itself.
    #[func]
    fn soldier_tick(&self, entity: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimPlaylotEntities.soldier_tick");
        soldier::tick(entity, delta, &Cell::new(None));
    }

    /// The armed NPC's `_drive_weapon`, for a script that calls it itself.
    #[func]
    fn drive_weapon(&self, entity: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotEntities.drive_weapon");
        soldier::drive_weapon(entity, &Cell::new(None));
    }

    /// The armed NPC's `holds_melee`.
    #[func]
    fn soldier_holds_melee(&self, entity: Gd<Object>) -> bool {
        crate::calls::hit("GSSimPlaylotEntities.soldier_holds_melee");
        soldier::holds_melee(entity)
    }

    /// Sets an armed NPC's weapon context back to a new one's values.
    #[func]
    fn soldier_context(&self, ctx: Gd<Object>) -> Gd<Object> {
        crate::calls::hit("GSSimPlaylotEntities.soldier_context");
        soldier::reset_context(ctx)
    }

    /// Fills `out` with the senses rows of the entities that may look at `now` together.
    #[func]
    pub(crate) fn rows_to_sense(&self, entities: AnyArray, now: f64, tick: i64, out: Variant) {
        crate::calls::hit("GSSimPlaylotEntities.rows_to_sense");
        KEYS.with(|k| {
            for row in entities.iter_shared() {
                let Some(mut entity) = object(&row) else {
                    continue;
                };
                if ENTITY.own(&entity) & ROW == 0 {
                    continue;
                }
                let sensed = if SOLDIER.own(&entity) & SOLDIER_ROW == 0 {
                    soldier_row(entity, now, tick, k)
                } else {
                    object(&entity.call(&k.row_to_sense, &[now.to_variant(), tick.to_variant()]))
                };
                if let Some(sensed) = sensed {
                    out.call(&k.append, &[sensed.to_variant()]);
                }
            }
        });
    }

    /// The armed NPC's `row_to_sense`, for a script that calls it itself.
    #[func]
    fn soldier_row(&self, entity: Gd<Object>, now: f64, tick: i64) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimPlaylotEntities.soldier_row");
        KEYS.with(|k| soldier_row(entity, now, tick, k))
    }
}
