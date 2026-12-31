//! What Zombie Zone's survivors hold of the motor's modifiers, put on and taken off without a script call: the insert,
//! refresh and removal of `GSFpsMotorBase.add_modifier` and `remove_modifier` for the ones that push nobody.

use crate::any_dict::AnySet as _;
use crate::names::{held, names, read};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// A slow this close to none is none (`ZzController.goo_slow`).
const NO_SLOW: f64 = 0.999;

names!(Keys {
    motor,
    state,
    tick,
    modifiers,
    modifier_defs,
    _modifier_order,
    _tick_rate_hint,
    duration_sec,
    refreshable,
    max_speed_scale,
});

pub struct ZzModifiers {
    k: Keys,
    limp: StringName,
    /// `ZzController.GOO_SLOW_PREFIX` and a number, one per step of the puddles' slow.
    goo: [StringName; 3],
}

impl Default for ZzModifiers {
    fn default() -> Self {
        Self {
            k: Keys::default(),
            limp: "zz_limp".into(),
            goo: ["zz_goo_slow_0", "zz_goo_slow_1", "zz_goo_slow_2"].map(StringName::from),
        }
    }
}

/// A motor's registered modifiers and the state that holds some.
struct Worn {
    motor: Gd<Object>,
    state: Gd<Object>,
    held: Array<Vector2i>,
}

fn int32(of: i64) -> i32 {
    i32::try_from(of).unwrap_or(i32::MAX)
}

impl ZzModifiers {
    fn worn(&self, controller: &Gd<Object>) -> Option<Worn> {
        let state: Gd<Object> = held(controller, &self.k.state)?;
        Some(Worn {
            motor: held(controller, &self.k.motor)?,
            held: state.get(&self.k.modifiers).try_to().ok()?,
            state,
        })
    }

    fn index(&self, worn: &Worn, id: &StringName) -> Option<i32> {
        let order: AnyArray = worn.motor.get(&self.k._modifier_order).try_to().ok()?;
        let id = id.to_variant();
        let at = order.iter_shared().position(|other| other == id)?;
        i32::try_from(at).ok()
    }

    fn definition(&self, worn: &Worn, id: &StringName) -> Option<Gd<Object>> {
        let all: AnyDictionary = worn.motor.get(&self.k.modifier_defs).try_to().ok()?;
        all.get(id)?.try_to().ok()
    }

    fn put_on(&self, worn: &mut Worn, id: &StringName) {
        let (Some(index), Some(definition)) = (self.index(worn, id), self.definition(worn, id))
        else {
            return;
        };
        let seconds: f64 = read(&definition, &self.k.duration_sec);
        let expiry = if seconds > 0.0 {
            let rate: f64 = read(&worn.motor, &self.k._tick_rate_hint);
            read::<i64>(&worn.state, &self.k.tick) + (seconds * rate).ceil() as i64
        } else {
            -1
        };
        let entry = Vector2i::new(index, int32(expiry));
        // Kept in the order of the index: two machines that applied the same set hold it alike.
        let slot = worn
            .held
            .iter_shared()
            .take_while(|other| other.x < index)
            .count();
        if worn.held.get(slot).is_none_or(|other| other.x != index) {
            worn.held.insert(slot, entry);
        } else if read(&definition, &self.k.refreshable) {
            worn.held.set(slot, entry);
        }
    }

    fn take_off(&self, worn: &mut Worn, id: &StringName) {
        if worn.held.is_empty() {
            return;
        }
        let Some(index) = self.index(worn, id) else {
            return;
        };
        let at = worn.held.iter_shared().position(|other| other.x == index);
        if let Some(at) = at {
            worn.held.remove(at);
        }
    }

    /// Replace the weight definition at its existing network index and update the active set.
    pub(crate) fn weight(&self, controller: &Gd<Object>, scale: f64) {
        let Some(mut worn) = self.worn(controller) else {
            return;
        };
        let id = StringName::from("zz_weight");
        let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(
            "res://addons/gs_player_controller/fp/core/gs_fps_modifier.gd",
        ) else {
            return;
        };
        let Ok(mut modifier) = script.call("new", &[]).try_to::<Gd<Object>>() else {
            return;
        };
        modifier.set("id", &id.to_variant());
        modifier.set("max_speed_scale", &scale.clamp(0.05, 1.0).to_variant());
        let mut order = worn
            .motor
            .get(&self.k._modifier_order)
            .to::<Array<StringName>>();
        if !order.contains(&id) {
            if order.len() >= 48 {
                return;
            }
            order.push(&id);
        }
        let mut definitions = worn.motor.get(&self.k.modifier_defs).to::<AnyDictionary>();
        definitions.set(&id, &modifier.to_variant());
        if scale < NO_SLOW {
            self.put_on(&mut worn, &id)
        } else {
            self.take_off(&mut worn, &id)
        }
    }

    pub(crate) fn change(&self, controller: &Gd<Object>, key: &str, on: bool) {
        let id = StringName::from(key);
        if crate::zz_own::says_again(controller, &["add_modifier", "remove_modifier"]) {
            controller.clone().call(
                if on {
                    "add_modifier"
                } else {
                    "remove_modifier"
                },
                vslice![id],
            );
            return;
        }
        let Some(mut worn) = self.worn(controller) else {
            return;
        };
        if on {
            self.put_on(&mut worn, &id);
        } else {
            self.take_off(&mut worn, &id);
        }
    }

    /// Limps from now on, or no longer.
    pub fn limp(&self, controller: &Gd<Object>, on: bool) {
        let Some(mut worn) = self.worn(controller) else {
            return;
        };
        if !on {
            self.take_off(&mut worn, &self.limp);
        } else if !self
            .index(&worn, &self.limp)
            .is_some_and(|index| worn.held.iter_shared().any(|other| other.x == index))
        {
            self.put_on(&mut worn, &self.limp);
        }
    }

    /// `ZzController.goo_slow`: the step nearest `factor` is put on or refreshed, the others come off.
    pub fn goo_slow(&self, controller: &Gd<Object>, factor: f64) {
        if factor >= NO_SLOW {
            return;
        }
        let Some(mut worn) = self.worn(controller) else {
            return;
        };
        let off = |id: &StringName| {
            self.definition(&worn, id).map_or(f64::INFINITY, |step| {
                (read::<f64>(&step, &self.k.max_speed_scale) - factor).abs()
            })
        };
        let away = [off(&self.goo[0]), off(&self.goo[1]), off(&self.goo[2])];
        let mut best = 0;
        for (i, far) in away.iter().enumerate() {
            if *far < away[best] {
                best = i;
            }
        }
        for (i, id) in self.goo.iter().enumerate() {
            if i == best {
                self.put_on(&mut worn, id);
            } else {
                self.take_off(&mut worn, id);
            }
        }
    }
}
