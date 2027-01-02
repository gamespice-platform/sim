//! `GSSimFpsDraw`: where `GSFpsController` is drawn between two ticks (`render_state`, `render_position`).
//!
//! The render clock belongs to gs-net or to the game, so its `render_alpha` stays one call by name.

use godot::classes::Engine;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

static CONTROLLER: Stock = Stock::new("gs_fps_controller.gd", &["render_state", "render_position"]);
static CLOCK: Stock = Stock::new("gs_net_clock.gd", &["render_alpha"]);

pub(crate) fn render_state(controller: Gd<Object>) -> Variant {
    render_state_at(controller, None)
}

/// [fn render_state] at `alpha` of the last tick, or by the controller's own clock.
pub(crate) fn render_state_at(mut controller: Gd<Object>, alpha: Option<f64>) -> Variant {
    if CONTROLLER.own(&controller) & 1 != 0 || !CONTROLLER.extends(&controller) {
        let asked: Vec<Variant> = alpha.iter().map(ToGodot::to_variant).collect();
        return controller.call("render_state", &asked);
    }
    let Ok(draw) = controller.get("_native_draw").try_to::<Gd<GSSimFpsDraw>>() else {
        return Variant::nil();
    };
    let reuse = controller.get("render_reuse").booleanize();
    draw.bind()
        .state(controller, alpha.unwrap_or(-1.0), reuse)
        .to_variant()
}

pub(crate) fn render_position(mut controller: Gd<Object>) -> Vector3 {
    if !CONTROLLER.extends(&controller) || CONTROLLER.own(&controller) & 2 != 0 {
        return controller
            .call("render_position", &[])
            .try_to()
            .unwrap_or_default();
    }
    let Ok(draw) = controller.get("_native_draw").try_to::<Gd<GSSimFpsDraw>>() else {
        return Vector3::ZERO;
    };
    draw.bind().position(controller, -1.0)
}

/// `GSFpsController.Drive.LOCAL` and `REMOTE`.
const DRIVE_LOCAL: i64 = 0;
const DRIVE_REMOTE: i64 = 2;

names!(Keys {
    drive, tick_rate, state, previous = "_previous_state", back = "_position_two_back", accumulator = "_accumulator",
    clock = "render_clock", render_alpha, position, crouch_fraction,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Where this frame sits: the fraction of the last tick, and how far outside it the clock says it is.
struct At {
    alpha: f64,
    beyond: f64,
}

/// The engine's `Vector3.lerp`: single precision, `from + (to - from) * weight`.
fn lerp(from: Vector3, to: Vector3, weight: f64) -> Vector3 {
    from + (to - from) * weight as f32
}

/// The drawn position: before the previous tick, between the last two, or on along the last step.
fn place(at: &At, back: Vector3, prev: Vector3, now: Vector3) -> Vector3 {
    if at.beyond < 0.0 && back.is_finite() {
        return lerp(back, prev, 1.0 + at.beyond);
    }
    let mut out = lerp(prev, now, at.alpha);
    if at.beyond > 0.0 {
        out += (now - prev) * at.beyond as f32;
    }
    out
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimFpsDraw {
    /// The clock last asked whether it has `render_alpha`, and its answer.
    clock: std::cell::Cell<Option<(InstanceId, bool)>>,
    /// The state `render_state` refills.
    buffer: std::cell::RefCell<Option<Gd<Object>>>,
}

#[godot_api]
impl GSSimFpsDraw {
    /// `GSFpsController.render_state`; `reuse` refills one state per controller rather than copying a new one.
    #[func]
    fn state(&self, controller: Gd<Object>, alpha: f64, reuse: bool) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFpsDraw.state");
        KEYS.with(|k| {
            let state: Gd<Object> = held(&controller, &k.state)?;
            let Some(at) = self.at(&controller, alpha, k) else {
                return Some(state);
            };
            let previous: Gd<Object> = held(&controller, &k.previous)?;
            let kept = if reuse {
                self.buffer.borrow().clone()
            } else {
                None
            };
            let mut out = match kept {
                Some(mut b) => {
                    crate::fps_state::copy_into(&mut b, &state);
                    b
                }
                None => {
                    let made = crate::fps_state::duplicate(&state)?;
                    if reuse {
                        *self.buffer.borrow_mut() = Some(made.clone());
                    }
                    made
                }
            };
            let position = place(
                &at,
                read(&controller, &k.back),
                crate::fps_state::read(&previous, "position"),
                crate::fps_state::read(&state, "position"),
            );
            let from: f64 = crate::fps_state::read(&previous, "crouch_fraction");
            let to: f64 = crate::fps_state::read(&state, "crouch_fraction");
            write(&mut out, &k.position, position);
            write(&mut out, &k.crouch_fraction, from + (to - from) * at.alpha);
            Some(out)
        })
    }

    /// `GSFpsController.render_position`: the same place without copying the state.
    #[func]
    fn position(&self, controller: Gd<Object>, alpha: f64) -> Vector3 {
        crate::calls::hit("GSSimFpsDraw.position");
        KEYS.with(|k| {
            let Some(state) = held::<Object>(&controller, &k.state) else {
                return Vector3::ZERO;
            };
            let now: Vector3 = crate::fps_state::read(&state, "position");
            let Some(at) = self.at(&controller, alpha, k) else {
                return now;
            };
            let Some(previous) = held::<Object>(&controller, &k.previous) else {
                return now;
            };
            place(
                &at,
                read(&controller, &k.back),
                crate::fps_state::read(&previous, "position"),
                now,
            )
        })
    }
}

impl GSSimFpsDraw {
    /// `None` for a controller that draws its state as it is: a remote one, or one with no tick rate.
    fn at(&self, controller: &Gd<Object>, alpha: f64, k: &Keys) -> Option<At> {
        let drive: i64 = read(controller, &k.drive);
        let rate: i64 = read(controller, &k.tick_rate);
        if drive == DRIVE_REMOTE || rate <= 0 {
            return None;
        }
        let mut beyond = 0.0;
        let mut alpha = alpha;
        if alpha < 0.0 {
            if drive == DRIVE_LOCAL {
                alpha = read::<f64>(controller, &k.accumulator) / (1.0 / rate as f64);
            } else if let Some(from) = self.clock_alpha(controller, k) {
                alpha = from.clamp(0.0, 1.0);
                beyond = from.clamp(-1.0, 2.0) - alpha;
            } else {
                alpha = Engine::singleton().get_physics_interpolation_fraction();
            }
        }
        Some(At {
            alpha: alpha.clamp(0.0, 1.0),
            beyond,
        })
    }

    /// The render clock's `render_alpha`, or `None` without a live clock that has one.
    fn clock_alpha(&self, controller: &Gd<Object>, k: &Keys) -> Option<f64> {
        let mut clock: Gd<Object> = held(controller, &k.clock)?;
        let id = clock.instance_id();
        let has = match self.clock.get() {
            Some((known, has)) if known == id => has,
            _ => {
                let has = clock.has_method(&k.render_alpha);
                self.clock.set(Some((id, has)));
                has
            }
        };
        if !has {
            return None;
        }
        #[cfg(feature = "net_core")]
        if CLOCK.own(&clock) == 0 && CLOCK.extends(&clock) {
            return Some(crate::net_clock_frame::render_alpha(&clock, -1.0, -1.0));
        }
        Some(
            clock
                .call(&k.render_alpha, &[])
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0),
        )
    }
}
