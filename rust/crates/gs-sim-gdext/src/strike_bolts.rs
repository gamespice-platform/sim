//! `GSSimStrikeBolts`: the lightning strikes a client has on screen. One call a frame fades the live ones and finds the
//! strikes that land in the ticks since the last frame. The view is asked to build a bolt when one lands and to end it
//! when it has faded, so a frame with no strike calls no script.

use crate::names::names;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{MeshInstance3D, Node3D, OmniLight3D};
use godot::prelude::*;

names!(Keys {
    strikes,
    draw_bolt = "_draw_bolt",
    end_bolt = "_end_bolt",
});

/// A gap this long is a join or a reload, not play: its strikes are not drawn.
const MAX_CATCH_UP: i64 = 64;
/// The column shows while more than this much of the flash is left.
const COLUMN_UNTIL: f64 = 0.4;

struct Bolt {
    column: Gd<MeshInstance3D>,
    /// None when the light budget refused one.
    light: Option<Gd<OmniLight3D>>,
    age: f64,
}

/// How much of a flash is left, from 1 to 0.
fn left(age: f64, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    1.0 - (age / seconds).clamp(0.0, 1.0)
}

/// Whether a strike on `tick` is due now that the clock went from `last` to `now`.
fn due(tick: i64, last: i64, now: i64) -> bool {
    last >= 0 && now - last < MAX_CATCH_UP && tick > last && tick <= now
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStrikeBolts {
    k: Keys,
    #[init(val = -1)]
    last_tick: i64,
    /// How long a flash lasts and how bright it starts.
    #[init(val = 0.35)]
    seconds: f64,
    #[init(val = 16.0)]
    energy: f64,
    bolts: Vec<Bolt>,
}

#[godot_api]
impl GSSimStrikeBolts {
    #[func]
    fn configure(&mut self, seconds: f64, energy: f64) {
        crate::calls::hit("GSSimStrikeBolts.configure");
        self.seconds = seconds;
        self.energy = energy;
    }

    /// One frame for `view`: `stage.strikes` holds `{tick, at}`, `now` is the match tick. Calls `view._draw_bolt(at)`,
    /// which returns `[column, light or null]`, and `view._end_bolt(light, column)`. True when the stage has any strikes.
    #[func]
    pub(crate) fn step(
        &mut self,
        view: Gd<Node3D>,
        stage: Gd<Object>,
        now: i64,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimStrikeBolts.step");
        let mut view = view;
        // Old bolts first, so a pooled node handed back this frame is never touched by the bolt that had it.
        self.fade(&mut view, delta);
        let strikes: AnyArray = stage
            .get(&self.k.strikes)
            .try_to()
            .unwrap_or_else(|_| VarArray::new().upcast_any_array());
        if now > self.last_tick && self.last_tick >= 0 {
            self.land(&mut view, &strikes, now);
        }
        self.last_tick = now;
        !strikes.is_empty()
    }

    /// Bolts on screen.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimStrikeBolts.count");
        self.bolts.len() as i64
    }

    #[func]
    fn column(&self, index: i64) -> Option<Gd<MeshInstance3D>> {
        crate::calls::hit("GSSimStrikeBolts.column");
        let bolt = self.bolts.get(usize::try_from(index).ok()?)?;
        Some(bolt.column.clone())
    }
}

impl GSSimStrikeBolts {
    fn fade(&mut self, view: &mut Gd<Node3D>, delta: f64) {
        let (seconds, energy) = (self.seconds, self.energy);
        for index in (0..self.bolts.len()).rev() {
            let bolt = &mut self.bolts[index];
            bolt.age += delta;
            let left = left(bolt.age, seconds);
            let column_alive = bolt.column.is_instance_valid();
            let light = bolt.light.as_mut().filter(|l| l.is_instance_valid());
            if left > 0.0 && column_alive {
                if let Some(light) = light {
                    light.set_param(
                        godot::classes::light_3d::Param::ENERGY,
                        (energy * left) as f32,
                    );
                }
                bolt.column.set_visible(left > COLUMN_UNTIL);
                continue;
            }
            let bolt = self.bolts.remove(index);
            if column_alive {
                let light = bolt.light.filter(|l| l.is_instance_valid());
                view.call(
                    &self.k.end_bolt,
                    &[light.to_variant(), bolt.column.to_variant()],
                );
            }
        }
    }

    fn land(&mut self, view: &mut Gd<Node3D>, strikes: &AnyArray, now: i64) {
        for strike in strikes.iter_shared() {
            let Ok(strike) = strike.try_to::<AnyDictionary>() else {
                continue;
            };
            let tick = strike.get("tick").and_then(|v| v.try_to::<i64>().ok());
            if !tick.is_some_and(|t| due(t, self.last_tick, now)) {
                continue;
            }
            let Some(at) = strike.get("at").and_then(|v| v.try_to::<Vector3>().ok()) else {
                continue;
            };
            let made = view.call(&self.k.draw_bolt, &[at.to_variant()]);
            let Ok(made) = made.try_to::<AnyArray>() else {
                continue;
            };
            let Some(column) = made.get(0).and_then(|v| v.try_to().ok()) else {
                continue;
            };
            let light = made.get(1).and_then(|v| v.try_to().ok());
            self.bolts.push(Bolt {
                column,
                light,
                age: 0.0,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strike_is_drawn_once_on_its_tick() {
        assert!(due(300, 299, 300));
        assert!(!due(300, 300, 301));
        assert!(due(300, 297, 302));
        assert!(!due(300, -1, 300));
        assert!(!due(300, 200, 300));
    }

    #[test]
    fn a_flash_fades_to_nothing() {
        assert_eq!(left(0.0, 0.35), 1.0);
        assert!((left(0.175, 0.35) - 0.5).abs() < 1e-9);
        assert_eq!(left(0.4, 0.35), 0.0);
        assert_eq!(left(0.0, 0.0), 0.0);
    }
}
