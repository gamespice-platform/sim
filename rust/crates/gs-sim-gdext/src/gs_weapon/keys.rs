//! A player’s use and drop keys over weapons on the floor.

#[cfg(not(feature = "weapon"))]
use crate::drop_reach::may_reach;
use crate::names::{names, read, write};
use godot::prelude::*;

names!(Keys {
    // a hold
    hold,
    hold_time,
    progress,
    _down,
    _fired,
    // a key
    _was_down,
    _holding,
    _held_id,
    // the drops and their rules
    rules,
    key_hold,
    drop_key_hold,
    // a prompt
    can_take,
    mode,
    // an arsenal and its slot
    current,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const NONE: i64 = 0;
const TAP: i64 = 1;
const HOLD: i64 = 2;

fn object(from: &Gd<Object>, key: &StringName) -> Option<Gd<Object>> {
    from.get(key).try_to::<Option<Gd<Object>>>().ok().flatten()
}

fn cancel(hold: &mut Gd<Object>, k: &Keys) {
    write(hold, &k._down, -1.0);
    write(hold, &k._fired, false);
    write(hold, &k.progress, 0.0);
}

fn hold_step(hold: &mut Gd<Object>, pressed: bool, delta: f64, active: bool, k: &Keys) -> i64 {
    let mut down: f64 = read(hold, &k._down);
    if !active || !pressed {
        let tapped = active && down >= 0.0 && !read::<bool>(hold, &k._fired);
        cancel(hold, k);
        return if tapped { TAP } else { NONE };
    }
    let mut fired = down >= 0.0 && read(hold, &k._fired);
    down = down.max(0.0) + delta;
    let time: f64 = read(hold, &k.hold_time);
    let reached = down >= time && !fired;
    fired |= reached;
    write(hold, &k._down, down);
    write(hold, &k._fired, fired);
    write(hold, &k.progress, (down / time.max(0.01)).clamp(0.0, 1.0));
    if reached { HOLD } else { NONE }
}

/// One frame of the use key's ring over the prompt `info` says; how full it is, 0 to 1. Only the weapon in hand, or a
/// replacement the rules put behind a hold, runs one.
pub(crate) fn fill(
    hold: &mut Gd<Object>,
    info: &VarDictionary,
    pressed: bool,
    delta: f64,
    hold_time: f64,
) -> f64 {
    KEYS.with(|k| {
        write(hold, &k.hold_time, hold_time);
        let active = info
            .get("mode")
            .is_some_and(|mode| mode.stringify() == "ammo")
            || info.get("hold").is_some_and(|held| held.booleanize());
        hold_step(hold, pressed, delta, active, k);
        read(hold, &k.progress)
    })
}

/// `GSWeaponDropRules.key_hold_for`: the class's own hold when it sets one of 0 or more, else the rules'.
fn wait_for(rules: &Gd<Object>, source: Option<&Gd<Object>>, k: &Keys) -> f64 {
    let own = source.map(|s| s.get(&k.drop_key_hold)).and_then(|v| {
        v.try_to::<f64>()
            .ok()
            .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
    });
    own.filter(|own| *own >= 0.0)
        .unwrap_or_else(|| read(rules, &k.key_hold))
}

fn current_id(arsenal: &mut Gd<Object>, k: &Keys) -> StringName {
    if !arsenal.has_method(&k.current) {
        return StringName::default();
    }
    let slot = crate::held_slot::current(arsenal).try_to::<Option<Gd<Object>>>();
    let Some(slot) = slot.ok().flatten() else {
        return StringName::default();
    };
    super::inventory::slot_id(&slot)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponKeys {}

#[godot_api]
impl GSSimWeaponKeys {
    /// `GSWeaponUseHold.step`: 0 nothing, 1 a tap, 2 a hold.
    #[func]
    pub(crate) fn hold(
        &self,
        mut hold: Gd<Object>,
        pressed: bool,
        delta: f64,
        active: bool,
    ) -> i64 {
        crate::calls::hit("GSSimWeaponKeys.hold");
        KEYS.with(|k| hold_step(&mut hold, pressed, delta, active, k))
    }

    /// `GSWeaponUseKey.client_progress`.
    #[func]
    fn fill(
        &self,
        mut hold: Gd<Object>,
        info: VarDictionary,
        pressed: bool,
        delta: f64,
        hold_time: f64,
    ) -> f64 {
        crate::calls::hit("GSSimWeaponKeys.fill");
        fill(&mut hold, &info, pressed, delta, hold_time)
    }

    /// `GSWeaponUseKey.step`. [param who] is `[taker_id, taker_team]`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn use_key(
        &self,
        mut key: Gd<Object>,
        mut drops: Gd<Object>,
        arsenal: Option<Gd<Object>>,
        position: Vector3,
        direction: Vector3,
        who: Vector2i,
        pressed: bool,
        delta: f64,
        source: Option<Gd<Object>>,
    ) -> bool {
        crate::calls::hit("GSSimWeaponKeys.use_key");
        KEYS.with(|k| {
            let was_down: bool = read(&key, &k._was_down);
            let Some(mut hold) = object(&key, &k.hold) else {
                return false;
            };
            if !pressed && !was_down && read::<f64>(&hold, &k._down) < 0.0 {
                return false;
            }
            write(&mut key, &k._was_down, pressed);
            let class = source.to_variant();
            #[cfg(feature = "weapon")]
            let info = crate::weapon_ticks::pickup::prompt(
                &mut drops,
                arsenal.clone(),
                position,
                direction,
                &class,
                i64::from(who.y),
            );
            #[cfg(not(feature = "weapon"))]
            let info = if may_reach(&drops, position, &class, false) {
                let args = [
                    arsenal.to_variant(),
                    position.to_variant(),
                    direction.to_variant(),
                    class,
                    who.y.to_variant(),
                ];
                crate::any_dict::element(&drops.call(&k.prompt_for, &args))
            } else {
                VarDictionary::new()
            };
            let flag = |name: &StringName, or: bool| {
                info.get(name).and_then(|v| v.try_to().ok()).unwrap_or(or)
            };
            if info.is_empty() || !flag(&k.can_take, true) {
                cancel(&mut hold, k);
                return false;
            }
            if let Some(rules) = object(&drops, &k.rules) {
                let time: f64 = read(&rules, &k.hold_time);
                write(&mut hold, &k.hold_time, time);
            }
            let mut take = |held: bool| {
                #[cfg(feature = "weapon")]
                {
                    crate::weapon_ticks::pickup::use_key(
                        &mut drops,
                        arsenal.clone(),
                        position,
                        direction,
                        i64::from(who.x),
                        &source.to_variant(),
                        held,
                    );
                }
                #[cfg(not(feature = "weapon"))]
                drops.call(
                    &k.take,
                    &[
                        arsenal.to_variant(),
                        position.to_variant(),
                        direction.to_variant(),
                        who.x.to_variant(),
                        source.to_variant(),
                        held.to_variant(),
                    ],
                );
            };
            let ammo = info
                .get(&k.mode)
                .is_some_and(|mode| mode.to_string() == "ammo");
            if !ammo && !flag(&k.hold, false) {
                cancel(&mut hold, k);
                if pressed && !was_down {
                    take(false);
                }
                return pressed;
            }
            let event = hold_step(&mut hold, pressed, delta, true, k);
            if event != NONE {
                take(event == HOLD);
            }
            pressed || event != NONE
        })
    }

    /// `GSWeaponDropKey.step`: the id of what was thrown this tick, or 0.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drop_key(
        &self,
        mut key: Gd<Object>,
        mut drops: Gd<Object>,
        arsenal: Option<Gd<Object>>,
        origin: Vector3,
        aim: Vector3,
        owner: i64,
        pressed: bool,
        delta: f64,
        source: Option<Gd<Object>>,
        inherit: Vector3,
    ) -> i64 {
        crate::calls::hit("GSSimWeaponKeys.drop_key");
        KEYS.with(|k| {
            let was_down: bool = read(&key, &k._was_down);
            let holding: bool = read(&key, &k._holding);
            let Some(mut hold) = object(&key, &k.hold) else {
                return 0;
            };
            if !pressed && !was_down && !holding && read::<f64>(&hold, &k._down) < 0.0 {
                return 0;
            }
            write(&mut key, &k._was_down, pressed);
            let Some(rules) = object(&drops, &k.rules) else {
                return 0;
            };
            let wait = wait_for(&rules, source.as_ref(), k);
            let throws = if wait <= 0.0 {
                cancel(&mut hold, k);
                pressed && !was_down
            } else {
                let now = arsenal
                    .clone()
                    .map(|mut a| current_id(&mut a, k))
                    .unwrap_or_default();
                if pressed && !holding {
                    write(&mut key, &k._holding, true);
                    write(&mut key, &k._held_id, now);
                } else if holding && now != read::<StringName>(&key, &k._held_id) {
                    // The weapon changed mid-hold: the new one must not be thrown by a press meant for the old.
                    cancel(&mut hold, k);
                    write(&mut key, &k._holding, false);
                    write(&mut key, &k._held_id, StringName::default());
                    return 0;
                }
                if !pressed {
                    write(&mut key, &k._holding, false);
                }
                write(&mut hold, &k.hold_time, wait);
                hold_step(&mut hold, pressed, delta, true, k) == HOLD
            };
            if !throws {
                return 0;
            }
            #[cfg(feature = "weapon")]
            return crate::weapon_ticks::spawn::throw(
                &mut drops,
                arsenal,
                origin,
                aim,
                owner,
                &source.to_variant(),
                inherit,
            );
            #[cfg(not(feature = "weapon"))]
            let args = [
                arsenal.to_variant(),
                origin.to_variant(),
                aim.to_variant(),
                owner.to_variant(),
                source.to_variant(),
                inherit.to_variant(),
            ];
            #[cfg(not(feature = "weapon"))]
            drops.call(&k.throw, &args).try_to_relaxed().unwrap_or(0)
        })
    }
}
