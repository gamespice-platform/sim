//! The parts of a think's end by the names script has for them: `GSBotBrain`'s own methods are one call each to
//! these, for the thinks script still walks and for a class that calls its parent's.

use super::ask;
use super::finish::{self, Think};
use super::{life, sensed, think, unstick, walked};
use crate::brain::GSSimBotMind;
use godot::prelude::*;

type Obj = Gd<Object>;

/// Where a think's answer keeps what [`finish::taken`] reads.
const ROW: usize = 28;

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// `GSBotBrain.think`: `brain`'s whole think at `now` for its body `me` in `world`, onto the new intent `out`. The
    /// answer is the intent.
    #[func(gd_self)]
    fn think_whole(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Variant,
        world: Variant,
        now: f64,
        mut out: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimBotMind.think_whole");
        think::think(&mut brain, object(&me), object(&world), now, &mut out)
    }

    /// The answer `r` of [`Self::think_act`], asked at `since` (0 untimed) with `flags`, into `brain` and the intent:
    /// `GSBotBrain`'s T_* word, 0 with a walk still to do.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn think_taken(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        seen: Variant,
        world: Variant,
        now: f64,
        since: i64,
        flags: i64,
        r: PackedFloat64Array,
        mut out: Gd<Object>,
    ) -> i64 {
        crate::calls::hit("GSSimBotMind.think_taken");
        if r.len() < ROW {
            return finish::T_SCRIPT;
        }
        let seen = object(&seen);
        let t = Think {
            me: &me,
            seen: seen.as_ref(),
            world: object(&world),
            now,
        };
        finish::taken(&mut brain, &t, since, flags, r.as_slice(), &mut out)
    }

    /// `GSBotBrain._style_vantage`: whether the style of `brain` found a place to go to, away from `from`.
    #[func(gd_self)]
    fn vantage_taken(
        _this: Gd<Self>,
        brain: Gd<Object>,
        me: Gd<Object>,
        world: Variant,
        now: f64,
        from: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimBotMind.vantage_taken");
        let t = Think {
            me: &me,
            seen: None,
            world: object(&world),
            now,
        };
        ask::own_vantage(&brain, &t, from)
    }

    /// `GSBotBrain._finish`: the stock end of a think that got as far as `did`.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn think_end(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        world: Variant,
        p: Variant,
        now: f64,
        dt: f64,
        did: i64,
        mut out: Gd<Object>,
    ) {
        crate::calls::hit("GSSimBotMind.think_end");
        let t = Think {
            me: &me,
            seen: None,
            world: object(&world),
            now,
        };
        finish::end(&mut brain, &t, &p, dt, did, &mut out);
    }

    /// `GSBotBrain._free_if_stuck`.
    #[func(gd_self)]
    fn think_free(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        world: Variant,
        now: f64,
        mut out: Gd<Object>,
    ) {
        crate::calls::hit("GSSimBotMind.think_free");
        let t = Think {
            me: &me,
            seen: None,
            world: object(&world),
            now,
        };
        finish::free(&mut brain, &t, &mut out);
    }

    /// `GSBotBrain._stuck_act`.
    #[func(gd_self)]
    fn think_stuck(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        world: Variant,
        mut out: Gd<Object>,
    ) {
        crate::calls::hit("GSSimBotMind.think_stuck");
        let t = Think {
            me: &me,
            seen: None,
            world: object(&world),
            now: 0.0,
        };
        finish::stuck(&mut brain, &t, &mut out);
    }

    /// `GSBotBrain._side_floor`.
    #[func(gd_self)]
    fn think_side_floor(
        _this: Gd<Self>,
        brain: Gd<Object>,
        me: Gd<Object>,
        world: Variant,
    ) -> bool {
        crate::calls::hit("GSSimBotMind.think_side_floor");
        let t = Think {
            me: &me,
            seen: None,
            world: object(&world),
            now: 0.0,
        };
        finish::stock_floor(&brain, &t)
    }

    /// A walk of this mind's into `brain`'s copy of the road: the corners `passed` and its W_* `events`.
    #[func(gd_self)]
    fn think_walked(_this: Gd<Self>, mut brain: Gd<Object>, passed: i64, events: i64, now: f64) {
        crate::calls::hit("GSSimBotMind.think_walked");
        walked::walked(&mut brain, passed, events, now);
    }

    /// Counts how long `brain` has fought from about `at`.
    #[func(gd_self)]
    fn think_standoff(_this: Gd<Self>, mut brain: Gd<Object>, at: Vector3, now: f64) {
        crate::calls::hit("GSSimBotMind.think_standoff");
        walked::standoff(&mut brain, at, now);
    }

    /// The phase a think of this mind left `style` in: its stream's counter, the phase, the phases begun.
    #[func(gd_self)]
    fn style_taken(_this: Gd<Self>, mut style: Gd<Object>, counter: f64, phase: f64, begun: f64) {
        crate::calls::hit("GSSimBotMind.style_taken");
        walked::style_told(&mut style, counter, phase, begun);
    }

    /// `GSBotTricks.apply`: this tick's tricks of `tricks` on `out`; `mind` null for its own.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tricks_apply(
        mut tricks: Gd<Object>,
        me: Gd<Object>,
        world: Variant,
        profile: Gd<Object>,
        mut rng: Gd<Object>,
        scene: StringName,
        up: f64,
        yaw: f64,
        now: f64,
        dt: f64,
        mut out: Gd<Object>,
        mind: Variant,
    ) {
        crate::calls::hit("GSSimBotMind.tricks_apply");
        let t = Think {
            me: &me,
            seen: None,
            world: object(&world),
            now,
        };
        let turn = finish::Turn { up, yaw, dt };
        let mind = mind.try_to::<Gd<Self>>().ok();
        finish::trick(
            &mut tricks,
            mind,
            &t,
            &profile,
            &mut rng,
            &scene,
            turn,
            &mut out,
        );
    }

    /// `GSBotUnstick.step`: the level of `stick` after a tick; `mind` null for its own.
    #[func]
    fn unstick_run(
        mut stick: Gd<Object>,
        at: Vector3,
        pushing: bool,
        now: f64,
        world: Variant,
        after: f64,
        mind: Variant,
    ) -> i64 {
        crate::calls::hit("GSSimBotMind.unstick_run");
        let mind = mind.try_to::<Gd<Self>>().ok();
        let world = object(&world);
        unstick::stepped(&mut stick, mind, at, pushing, now, world.as_ref(), after)
    }

    /// `GSBotUnstick.reset`.
    #[func]
    fn unstick_forget(mut stick: Gd<Object>, at: Vector3, now: f64) {
        crate::calls::hit("GSSimBotMind.unstick_forget");
        unstick::reset(&mut stick, at, now);
    }

    /// `GSBotBrain._dead`: `brain` forgets this life, and `out` is a dead bot's intent.
    #[func(gd_self)]
    fn life_dead(_this: Gd<Self>, mut brain: Gd<Object>, mut out: Gd<Object>) {
        crate::calls::hit("GSSimBotMind.life_dead");
        life::dead(&mut brain, &mut out);
    }

    /// `GSBotBrain._respawned`.
    #[func(gd_self)]
    fn life_respawned(_this: Gd<Self>, mut brain: Gd<Object>) {
        crate::calls::hit("GSSimBotMind.life_respawned");
        life::respawned(&mut brain);
    }

    /// `GSBotBrain._take_hurt`.
    #[func(gd_self)]
    fn sense_hurt(_this: Gd<Self>, mut brain: Gd<Object>, now: f64) {
        crate::calls::hit("GSSimBotMind.sense_hurt");
        sensed::hurt(&mut brain, now);
    }
}
