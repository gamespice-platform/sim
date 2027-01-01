//! The brain's walks for its own methods: `GSBotBrain`'s `_roam`, `_toward` and the rest go through these.

use super::{
    NAMES, Obj, Rest, stock_cover, stock_drift, stock_hide, stock_legs, stock_look, stock_nearest,
    stock_roam, stock_set_move, stock_toward,
};
use crate::brain::GSSimBotMind;
use crate::gs_bot::finish::Think;
use crate::names::read;
use godot::prelude::*;

fn think<'a>(me: &'a Obj, seen: Option<&'a Obj>, world: Option<Obj>, now: f64) -> Think<'a> {
    Think {
        me,
        seen,
        world,
        now,
    }
}

/// The stock steps, for the brain's methods of the same names.
#[godot_api(secondary)]
impl GSSimBotMind {
    /// `GSBotBrain._roam`.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn think_roam(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        world: Option<Gd<Object>>,
        p: Gd<Object>,
        now: f64,
        dt: f64,
        mut out: Gd<Object>,
    ) {
        crate::calls::hit("GSSimBotMind.think_roam");
        let t = think(&me, None, world, now);
        let w = Rest { t: &t, p: &p, dt };
        NAMES.with(|k| stock_roam(k, &mut brain, w, &mut out));
    }

    /// `GSBotBrain._nearest_enemy`.
    #[func(gd_self)]
    fn think_nearest_enemy(
        _this: Gd<Self>,
        me: Gd<Object>,
        world: Option<Gd<Object>>,
    ) -> Vector3 {
        crate::calls::hit("GSSimBotMind.think_nearest_enemy");
        let t = think(&me, None, world, 0.0);
        NAMES.with(|k| stock_nearest(k, &t, read(&me, &k.position)))
    }

    /// `GSBotBrain._toward`.
    #[func(gd_self)]
    fn think_toward(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        world: Option<Gd<Object>>,
        goal: Vector3,
    ) -> Vector2 {
        crate::calls::hit("GSSimBotMind.think_toward");
        let t = think(&me, None, world, 0.0);
        NAMES.with(|k| stock_toward(k, &mut brain, &t, goal))
    }

    /// `GSBotBrain._set_move`.
    #[func(gd_self)]
    fn think_set_move(_this: Gd<Self>, brain: Gd<Object>, mut out: Gd<Object>, dir: Vector2) {
        crate::calls::hit("GSSimBotMind.think_set_move");
        NAMES.with(|k| stock_set_move(k, &brain, &mut out, dir));
    }

    /// `GSBotBrain._drift`.
    #[func(gd_self)]
    fn think_drift(_this: Gd<Self>, brain: Gd<Object>, rate: f64, dt: f64) {
        crate::calls::hit("GSSimBotMind.think_drift");
        NAMES.with(|k| stock_drift(k, &brain, rate, dt));
    }

    /// `GSBotBrain._style_look`.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn think_style_look(
        _this: Gd<Self>,
        brain: Gd<Object>,
        eye: Vector3,
        dir: Vector2,
        kind: i64,
        at: Vector3,
        dt: f64,
    ) {
        crate::calls::hit("GSSimBotMind.think_style_look");
        NAMES.with(|k| stock_look(k, &brain, eye, dir, kind, at, dt));
    }

    /// `GSBotBrain._style_cover`, away from `foe`.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn think_cover(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        foe: Gd<Object>,
        world: Option<Gd<Object>>,
        now: f64,
        reload: bool,
        mut out: Gd<Object>,
    ) {
        crate::calls::hit("GSSimBotMind.think_cover");
        let t = think(&me, Some(&foe), world, now);
        NAMES.with(|k| stock_cover(k, &mut brain, &t, reload, &mut out));
    }

    /// `GSBotBrain._style_hide`, from `foe`.
    #[func(gd_self)]
    fn think_hide(
        _this: Gd<Self>,
        brain: Gd<Object>,
        me: Gd<Object>,
        foe: Gd<Object>,
        world: Option<Gd<Object>>,
        now: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.think_hide");
        let t = think(&me, Some(&foe), world, now);
        NAMES
            .with(|k| stock_hide(k, &brain, &t))
            .unwrap_or_else(|| PackedFloat64Array::from(&[0.0; 10][..]))
    }

    /// `GSBotBrain._style_legs`.
    #[func(gd_self)]
    fn think_legs(
        _this: Gd<Self>,
        mut brain: Gd<Object>,
        me: Gd<Object>,
        world: Option<Gd<Object>>,
        r: PackedFloat64Array,
        mut out: Gd<Object>,
    ) {
        crate::calls::hit("GSSimBotMind.think_legs");
        let t = think(&me, None, world, 0.0);
        NAMES.with(|k| stock_legs(k, &mut brain, &t, r.as_slice(), &mut out));
    }
}
