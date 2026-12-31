//! The whole tick of Prop Hunt's stand-ins, from the game itself: when they need the map's survey or their settings again,
//! where the sight rays run, the tallies written back and the old taunts dropped. The script keeps the survey and the
//! settings, each called by name only when it is due.

use super::gather::{Obj, val};
use super::minds::GSSimPropMinds;
use crate::roster_tick::{field, put};
use crate::sight::GSSimSightRay;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

/// The layers that stop a stand-in's sight.
const SOLID: [&str; 2] = ["world", "prop"];
/// Seconds a taunt is worth remembering.
const TAUNT_KEPT: f64 = 12.0;

impl GSSimPropMinds {
    /// Points `ray` at the game's world, stopped by walls and furniture.
    fn look_into(&mut self, ray: &mut Gd<GSSimSightRay>, game: &Obj) {
        let k = self.k.clone();
        let mask = *self.mask.get_or_insert_with(|| {
            let Some(mut physics) = field::<Obj>(game, &k.physics) else {
                return 1;
            };
            SOLID.iter().fold(0, |mask, layer| {
                let bit = physics.call(&k.layer_mask, &[StringName::from(*layer).to_variant()]);
                mask | bit.try_to::<i64>().unwrap_or(0)
            })
        });
        let space = game
            .clone()
            .try_cast::<Node3D>()
            .ok()
            .and_then(|node| node.get_world_3d())
            .and_then(|mut world| world.get_direct_space_state());
        ray.bind_mut().bind(
            space,
            mask,
            Array::new(),
            None,
            None,
            0,
            Vector3::ZERO,
            0.0,
            0.0,
        );
    }

    /// The tallies on the script, and its taunts without the ones too old to matter.
    fn tell(&self, script: &mut Obj, now: f64) {
        let k = &self.k;
        put(script, &k.tests_on_props, self.tests[0]);
        put(script, &k.tests_on_furniture, self.tests[1]);
        let Some(mut taunts) = field::<AnyArray>(script, &k._taunts) else {
            return;
        };
        while let Some(at) = taunts
            .get(0)
            .and_then(|row| row.try_to::<AnyDictionary>().ok())
            .and_then(|row| val::<f64>(&row, "t"))
        {
            if now - at <= TAUNT_KEPT {
                break;
            }
            taunts.remove(0);
        }
    }
}

#[godot_api(secondary)]
impl GSSimPropMinds {
    /// One tick of every stand-in of `script.game`. In a round `script._prepare()` surveys the map first; every `every` ticks
    /// `script._on_due()` hands the settings over again.
    #[func(gd_self)]
    pub(crate) fn run(this: Gd<Self>, script: Gd<Object>, ray: Gd<GSSimSightRay>, every: i64) {
        crate::calls::hit("GSSimPropMinds.run");
        let (mut this, mut script, mut ray) = (this, script, ray);
        let k = this.bind().k.clone();
        let Some(game) = field::<Obj>(&script, &k.game) else {
            return;
        };
        if !this.bind().any_bots(game.clone()) {
            return;
        }
        let phase: i64 = field(&game, &k.phase).unwrap_or(0);
        if phase != 0 {
            script.call(&k._prepare, &[]);
        }
        let tick: i64 = field(&game, &k._tick).unwrap_or(0);
        let tuned = this.bind().tuned_at;
        if tuned.is_none_or(|at| tick < at || tick - at >= every) {
            this.bind_mut().tuned_at = Some(tick);
            this.bind_mut().mask = None;
            script.call(&k._on_due, &[]);
        }
        this.bind_mut().look_into(&mut ray, &game);
        let rate: i64 = field(&game, &k.tick_rate).unwrap_or(1);
        let step = 1.0 / rate.max(1) as f64;
        let clock = PackedFloat64Array::from(&[
            tick as f64,
            step,
            phase as f64,
            field(&game, &k.phase_elapsed).unwrap_or(0.0),
            field::<i64>(&game, &k.round_number).unwrap_or(0) as f64,
        ]);
        this.bind_mut().drive(script.clone(), Some(ray), clock);
        this.bind().tell(&mut script, tick as f64 * step);
    }
}
