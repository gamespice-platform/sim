//! `GSSimFxGoo`: how much of the screen `GSFxScreenGoo` covers, from its applications and its status.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{CanvasItem, CanvasLayer, ICanvasLayer, Node, ShaderMaterial};
use godot::prelude::*;

struct Application {
    amount: f64,
    start: f64,
    seconds: f64,
    fade_in: f64,
    fade_out: f64,
}

/// One application's amount `t` seconds in.
fn envelope(peak: f64, seconds: f64, fade_in: f64, fade_out: f64, t: f64) -> f64 {
    if t < 0.0 || t >= seconds {
        return 0.0;
    }
    let up = if fade_in > 0.0 {
        (t / fade_in).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let down = if fade_out > 0.0 {
        ((seconds - t) / fade_out).clamp(0.0, 1.0)
    } else {
        1.0
    };
    peak * up.min(down)
}

fn move_toward(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else {
        from + (to - from).signum() * step
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxGoo {
    applied: Vec<Application>,
    clock: f64,
    target: f64,
    #[var(no_set)]
    status: f64,
    #[var(no_set)]
    amount: f64,
    #[var(no_set)]
    active: bool,
}

#[godot_api]
impl GSSimFxGoo {
    #[func]
    fn apply(&mut self, amount: f64, seconds: f64, fade_in: f64, fade_out: f64) {
        crate::calls::hit("GSSimFxGoo.apply");
        self.applied.push(Application {
            amount: amount.clamp(0.0, 1.0),
            start: self.clock,
            seconds: seconds.max(0.01),
            fade_in: fade_in.max(0.0),
            fade_out: fade_out.max(0.0),
        });
    }

    /// The amount a status holds: `stacks` of `per_stack` up to `most`, leaving over its last `fade_out` seconds.
    #[func]
    pub(crate) fn set_status(
        &mut self,
        stacks: i64,
        seconds_left: f64,
        per_stack: f64,
        most: f64,
        fade_out: f64,
    ) {
        crate::calls::hit("GSSimFxGoo.set_status");
        #[allow(clippy::cast_precision_loss)] // a handful of stacks
        let held = (stacks.max(0) as f64 * per_stack).min(most);
        let leaving = if stacks > 0 {
            (seconds_left / fade_out.max(0.001)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.target = held * leaving;
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimFxGoo.clear");
        self.applied.clear();
        self.target = 0.0;
        self.status = 0.0;
    }

    #[func]
    fn applications(&self) -> i64 {
        crate::calls::hit("GSSimFxGoo.applications");
        i64::try_from(self.applied.len()).unwrap_or(0)
    }

    /// One frame for `owner`, a `GSFxScreenGoo`: ages, sums and writes its overlay, emits its `active_changed`
    /// and stops its processing once nothing is left.
    #[func(gd_self)]
    fn advance(
        this: Gd<Self>,
        mut owner: Gd<Node>,
        shown: Gd<CanvasItem>,
        material: Gd<ShaderMaterial>,
        delta: f64,
        most: f64,
        fade_in: f64,
    ) {
        crate::calls::hit("GSSimFxGoo.advance");
        let mut goo = this.clone();
        // The borrow ends here: a listener may apply more goo.
        let said = goo.bind_mut().step(shown, material, delta, most, fade_in);
        if said & 1 != 0 {
            let active = goo.bind().active;
            owner.emit_signal("active_changed", &[active.to_variant()]);
        }
        if said & 2 == 0 {
            owner.set_process(false);
        }
    }
}

impl GSSimFxGoo {
    /// Bit 0: `active` changed; bit 1: something is still to be aged.
    #[allow(clippy::cast_possible_truncation)] // shader uniforms
    fn step(
        &mut self,
        mut shown: Gd<CanvasItem>,
        mut material: Gd<ShaderMaterial>,
        delta: f64,
        most: f64,
        fade_in: f64,
    ) -> i64 {
        self.clock += delta;
        let clock = self.clock;
        self.applied.retain(|a| clock - a.start < a.seconds);
        let mut total = 0.0;
        for a in self.applied.iter().rev() {
            total += envelope(a.amount, a.seconds, a.fade_in, a.fade_out, clock - a.start);
        }
        self.status = if delta > 0.0 {
            move_toward(self.status, self.target, 1.0 / fade_in.max(0.001) * delta)
        } else {
            self.target
        };
        self.amount = (total + self.status).min(most);
        let active = self.amount > 0.001;
        let changed = active != self.active;
        self.active = active;
        if changed || active {
            shown.set_visible(active);
            material.set_shader_parameter("amount", &self.amount.to_variant());
            material.set_shader_parameter("time_s", &clock.to_variant());
        }
        let busy = !self.applied.is_empty() || self.status > 0.0 || self.target > 0.0;
        i64::from(changed) | (i64::from(busy) << 1)
    }
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimFxGooNode {
    base: Base<CanvasLayer>,
}

#[godot_api]
impl ICanvasLayer for GSSimFxGooNode {
    fn process(&mut self, delta: f64) {
        let owner = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let Ok(native) = owner.get("_native").try_to::<Gd<GSSimFxGoo>>() else {
            let mut owner = owner;
            owner.set_process(false);
            return;
        };
        let (Ok(rect), Ok(material)) =
            (owner.get("_rect").try_to(), owner.get("_material").try_to())
        else {
            return;
        };
        let most = owner.get("max_amount").to();
        let fade = owner.get("status_fade_in").to();
        GSSimFxGoo::advance(native, owner, rect, material, delta, most, fade);
    }
}
