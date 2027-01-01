//! The whole tick of Prop Hunt's stand-ins, from the game itself: when they need the map's survey or their settings again,
//! where the sight rays run, the tallies written back and the old taunts dropped. The script keeps the survey and the
//! settings, each called by name only when it is due.

use super::gather::{Names, Obj, v3, val};
use super::minds::GSSimPropMinds;
use crate::roster_tick::{field, put};
use crate::sight::{GSSimSightRay, SightQuery};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

/// The layers that stop a stand-in's sight.
const SOLID: [&str; 2] = ["world", "prop"];
static SURVEY: Stock = Stock::new("ph_bots_survey.gd", &["_prepare"]);
/// Seconds a taunt is worth remembering.
const TAUNT_KEPT: f64 = 12.0;

/// Whether `script` has nothing left to survey: no map is up, or the one that is has been gone over.
fn surveyed(k: &Names, script: &Obj, game: &Obj) -> bool {
    if !SURVEY.extends(script) || SURVEY.own(script) != 0 {
        return false;
    }
    let Some(map) = field::<Obj>(game, &k.map) else {
        return true;
    };
    let id = field::<AnyDictionary>(game, &k.map_doc)
        .and_then(|doc| doc.get(&"id".to_variant()))
        .map_or_else(String::new, |id| id.stringify().to_string());
    let key = format!("{id}|{}", map.instance_id().to_i64());
    field::<GString>(script, &k._surveyed).is_some_and(|done| done.to_string() == key)
}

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
                mask | bit.try_to_relaxed::<i64>().unwrap_or(0)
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
    /// For each of `candidates` (feet), the share of the `watchers` within `reach` whose eye sees a head `head` over
    /// them, as `[{at, exposure, seen_by}]` (`GSBotHiding.survey`), past the walls and furniture of `script.game`. A game's
    /// own `_los(from, to)` is asked instead of the ray.
    #[func(gd_self)]
    fn survey(
        mut this: Gd<Self>,
        mut script: Obj,
        mut ray: Gd<GSSimSightRay>,
        candidates: PackedVector3Array,
        watchers: PackedVector3Array,
        reach: f64,
        head: f64,
    ) -> Array<VarDictionary> {
        crate::calls::hit("GSSimPropMinds.survey");
        let mut out = Array::new();
        let (k, asks) = {
            let this = this.bind();
            (this.k.clone(), this.own[2])
        };
        let Some(game) = field::<Obj>(&script, &k.game) else {
            return out;
        };
        this.bind_mut().look_into(&mut ray, &game);
        let conf = ray.bind().conf();
        let mut query = SightQuery::default();
        for &at in candidates.as_slice() {
            let target = at + Vector3::new(0.0, head as f32, 0.0);
            let (mut near, mut seen) = (0_i64, 0_i64);
            for &eye in watchers.as_slice() {
                let far = f64::from(v3(eye).distance_to(v3(target)));
                if far > reach || far < 1.0 {
                    continue;
                }
                near += 1;
                let clear = if asks {
                    script
                        .call(&k._los, &[eye.to_variant(), target.to_variant()])
                        .booleanize()
                } else {
                    conf.clear_to(&mut query, eye, target)
                };
                seen += i64::from(clear);
            }
            // Nobody within reach: as hidden as it is unvisited.
            let exposure = if near > 0 {
                seen as f64 / near as f64
            } else {
                0.5
            };
            out.push(&vdict! {"at" => at, "exposure" => exposure, "seen_by" => seen});
        }
        out
    }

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
        if phase != 0 && !surveyed(&k, &script, &game) {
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
