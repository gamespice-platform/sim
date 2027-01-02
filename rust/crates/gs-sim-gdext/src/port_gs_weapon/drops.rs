//! `GSSimWeaponDropReads`: what a script may still ask of a gs-weapon drops layer (`GSWeaponDrops`), answered in one call:
//! its revision, who is near a drop, the times of its rows, a class's own reach.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::RigidBody3D;
use godot::prelude::*;

use crate::weapon_ticks::{drops, mirror};

type Obj = Gd<Object>;

/// Added to a radius asked of the drop clock, so float rounding can only let a far drop through to the exact scan.
const REACH_PAD: f64 = 0.001;

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimWeaponDropReads {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWeaponDropReads {
    /// `GSWeaponDrops.revision`.
    #[func]
    fn revision(drops: Obj) -> i64 {
        crate::calls::hit("GSSimWeaponDropReads.revision");
        drops::rows(&drops).map_or_else(
            || drops.get("_revision").to(),
            |rows| crate::drop_reach::stock_revision(&mut drops.clone(), &rows),
        )
    }

    /// `GSWeaponDrops.any_in_reach`.
    #[func]
    fn any_in_reach(mut drops: Obj, position: Vector3, radius: f64) -> bool {
        crate::calls::hit("GSSimWeaponDropReads.any_in_reach");
        let Some(mut rows) = drops::rows(&drops) else {
            return false;
        };
        if drops::entries(&drops).is_empty() {
            return false;
        }
        let revision = crate::drop_reach::current_revision(&mut drops, &rows);
        rows.bind_mut()
            .any_within(position, radius + REACH_PAD, revision)
    }

    /// `GSWeaponDrops.players_in_reach`.
    #[func]
    fn players_in_reach(
        mut drops: Obj,
        players: AnyDictionary,
        lift: f64,
        radius: f64,
    ) -> AnyArray {
        crate::calls::hit("GSSimWeaponDropReads.players_in_reach");
        let Some(mut rows) = drops::rows(&drops) else {
            return VarArray::new().upcast_any_array();
        };
        let revision = crate::drop_reach::current_revision(&mut drops, &rows);
        rows.bind_mut()
            .players_within(players, lift, radius + REACH_PAD, revision)
            .to_variant()
            .to()
    }

    /// The clock's times written into every row of `_entries`, for a reader of all of them.
    #[func]
    fn sync_times(drops: Obj) {
        crate::calls::hit("GSSimWeaponDropReads.sync_times");
        let Some(mut rows) = drops::rows(&drops) else {
            return;
        };
        for (id, row) in drops::entries(&drops).iter_shared() {
            mirror::sync_row(&mut rows, id.to(), &mut row.to());
        }
    }

    /// `body` put away for the next drop of `weapon`, or freed when enough are kept.
    #[func]
    fn park(mut drops: Obj, body: Gd<RigidBody3D>, weapon: StringName, size: Vector3) {
        crate::calls::hit("GSSimWeaponDropReads.park");
        drops::park_stock(&mut drops, body, weapon, size);
    }

    /// Parks bodies for the weapons of `ids` from index `from` until `until_msec`, `start_depth` for one in `start` and
    /// `depth` for any other; the next index. A load step: each body is a node the layer's own `prewarm` builds.
    #[func]
    fn prewarm_until(
        mut drops: Obj,
        ids: AnyArray,
        from: i64,
        start: AnyArray,
        start_depth: i64,
        depth: i64,
        until_msec: i64,
    ) -> i64 {
        crate::calls::hit("GSSimWeaponDropReads.prewarm_until");
        let time = godot::classes::Time::singleton();
        let mut next = from.max(0);
        for id in ids.iter_shared().skip(next as usize) {
            if time.get_ticks_msec() as i64 >= until_msec {
                break;
            }
            let count = if start.contains(&id) {
                start_depth
            } else {
                depth
            };
            drops.call("prewarm", &[id, count.to_variant()]);
            next += 1;
        }
        next
    }

    /// `base` unless `source`, a player class or null, sets `key` to a number of 0 or more.
    #[func]
    fn class_number(source: Variant, key: StringName, base: f64) -> f64 {
        crate::calls::hit("GSSimWeaponDropReads.class_number");
        let Ok(source) = source.try_to::<Obj>() else {
            return base;
        };
        let own = source.get(&key);
        let own = match own.get_type() {
            VariantType::INT | VariantType::FLOAT => crate::game_frame::float(&own),
            _ => return base,
        };
        // Not `max`: a NaN is not below 0, so it is the class's own number.
        if own < 0.0 { base } else { own }
    }
}
