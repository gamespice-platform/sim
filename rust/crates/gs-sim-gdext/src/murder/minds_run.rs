//! The whole tick of Murder Mystery's stand-ins, from the game itself: when they need the map's survey or their settings again,
//! where the sight rays run, the doors as they stand, and the tallies written back. The script keeps the survey, the settings
//! and the chat, each called by name only when it is due.

use super::gather::Obj;
use super::minds::GSSimMurderMinds;
use crate::gs_npc_ai::annotate::survey::Survey;
use crate::roster_tick::{field, put};
use crate::sight::GSSimSightRay;
use crate::stock::Stock;
use godot::builtin::{AnyDictionary, VarDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

/// The layers that stop a stand-in's sight.
const SOLID: [&str; 3] = ["world", "prop", "toy"];
/// What a script calls the tallies of [`GSSimMurderMinds::counts`], in their order.
const TALLIES: [&str; 4] = ["shots", "stabs", "draws", "fetched"];
static SURVEY: Survey = Survey {
    script: Stock::new("mm_bots_state.gd", &["_prepare"]),
    begun: "_baked",
    ms: "annotate_ms",
    steps: Some("_job_steps"),
    slices: 6,
    heavy: 1,
    ahead: false,
};

impl GSSimMurderMinds {
    /// Tick, seconds a tick, phase and seconds left, as [`Self::drive`] reads them.
    fn clock_of(&self, game: &mut Obj) -> PackedFloat64Array {
        let k = self.k.clone();
        let tick: i64 = field(game, &k._tick).unwrap_or(0);
        let rate: i64 = field(game, &k.tick_rate).unwrap_or(1);
        let phase: i64 = field(game, &k.phase).unwrap_or(0);
        let left = game.call(&k.seconds_left, &[]).try_to::<f64>();
        PackedFloat64Array::from(&[
            tick as f64,
            1.0 / rate.max(1) as f64,
            phase as f64,
            left.unwrap_or(0.0),
        ])
    }

    /// Points `ray` at the game's world, stopped by walls, furniture and toys.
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

    /// The tallies, on the script that shows them.
    fn tell(&self, script: &mut Obj) {
        let k = &self.k;
        if let Some(mut counts) = field::<VarDictionary>(script, &k.counts) {
            for (name, count) in TALLIES.iter().zip(self.counts) {
                counts.set(*name, count);
            }
        }
        put(script, &k.doors_shut, self.counts[TALLIES.len()]);
        put(script, &k.longest_stuck, self.stuck.seconds);
        put(
            script,
            &k.longest_stuck_at,
            super::gather::gv(self.stuck.at),
        );
        let who = self.stuck.who.clone();
        put(script, &k.longest_stuck_who, who);
    }
}

#[godot_api(secondary)]
impl GSSimMurderMinds {
    /// One tick of every stand-in of `script.game`. In a round the map is surveyed first ([`Survey`]); every `every` ticks
    /// `script._on_due()` hands the settings over again; `script._on_lines(lines)` gets what they would say, if anything.
    #[func(gd_self)]
    pub(crate) fn run(this: Gd<Self>, script: Gd<Object>, ray: Gd<GSSimSightRay>, every: i64) {
        crate::calls::hit("GSSimMurderMinds.run");
        let (mut this, mut script, mut ray) = (this, script, ray);
        let k = this.bind().k.clone();
        let Some(mut game) = field::<Obj>(&script, &k.game) else {
            return;
        };
        if !this.bind().any_bots(game.clone()) {
            return;
        }
        if field::<i64>(&game, &k.phase).unwrap_or(0) != 0 {
            SURVEY.run(&game, &mut script);
        }
        let tick: i64 = field(&game, &k._tick).unwrap_or(0);
        let tuned = this.bind().tuned_at;
        if tuned.is_none_or(|at| tick < at || tick - at >= every) {
            this.bind_mut().tuned_at = Some(tick);
            this.bind_mut().mask = None;
            script.call(&k._on_due, &[]);
        }
        let doors = field::<Obj>(&game, &k.map).and_then(|map| field::<Obj>(&map, &k.doors));
        let state = doors
            .clone()
            .and_then(|mut doors| {
                static DOORS: Stock = Stock::new("mm_doors.gd", &["bound_state"]);
                if DOORS.extends(&doors) && DOORS.own(&doors) == 0 {
                    return field(&doors, &"_state".into());
                }
                doors.call(&k.bound_state, &[]).try_to().ok()
            });
        let reach = doors
            .filter(|_| state.is_some())
            .and_then(|doors| field(&doors, &k._reach));
        let clock = this.bind().clock_of(&mut game);
        this.bind_mut().look_into(&mut ray, &game);
        let lines = this
            .bind_mut()
            .drive(script.clone(), Some(ray), state, reach, clock);
        this.bind().tell(&mut script);
        if !lines.is_empty() {
            script.call(&k._on_lines, &[lines.to_variant()]);
        }
    }

    /// Somebody in the game died: whoever saw or heard it takes note, and `script._on_lines(lines)` gets what they say.
    #[func(gd_self)]
    fn died_in(
        this: Gd<Self>,
        script: Gd<Object>,
        ray: Gd<GSSimSightRay>,
        victim: StringName,
        by: StringName,
    ) {
        crate::calls::hit("GSSimMurderMinds.died_in");
        let (mut this, mut script, mut ray) = (this, script, ray);
        let k = this.bind().k.clone();
        let Some(mut game) = field::<Obj>(&script, &k.game) else {
            return;
        };
        let known = field::<AnyDictionary>(&game, &k.players)
            .is_some_and(|players| players.contains_key(&victim.to_variant()));
        if !known {
            return;
        }
        let clock = this.bind().clock_of(&mut game);
        this.bind_mut().look_into(&mut ray, &game);
        let lines = this
            .bind_mut()
            .died(script.clone(), Some(ray), clock, victim, by);
        if !lines.is_empty() {
            script.call(&k._on_lines, &[lines.to_variant()]);
        }
    }

    /// Whether stand-in `me` of `script.game` sees `other` now.
    #[func(gd_self)]
    fn sees_in(
        this: Gd<Self>,
        script: Gd<Object>,
        ray: Gd<GSSimSightRay>,
        me: StringName,
        other: StringName,
    ) -> bool {
        crate::calls::hit("GSSimMurderMinds.sees_in");
        let (mut this, mut ray) = (this, ray);
        let k = this.bind().k.clone();
        let Some(mut game) = field::<Obj>(&script, &k.game) else {
            return false;
        };
        let clock = this.bind().clock_of(&mut game);
        this.bind_mut().look_into(&mut ray, &game);
        this.bind_mut().sees(script, Some(ray), clock, me, other)
    }
}
