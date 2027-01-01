//! How a `GSNpcAiCharacter` moves its eyes and its nerves: the turn of its view, the glances, the reaction, the strafe.

use std::f64::consts::TAU;

use godot::prelude::*;
use gs_sim_npcai::chance::unit;

use crate::names::{names, read, write};

names!(Keys {
    aim_accuracy,
    aim_skill,
    fire_throttle,
    glance,
    hesitate,
    hurt_delay,
    over_amt = "_over_amt",
    over_axis = "_over_axis",
    overshoot,
    peak_turn = "_peak_turn",
    reaction_jitter,
    reaction_time,
    seed_value,
    strafe_jitter,
    track_lag,
    turns = "_turns",
    vel_at = "_vel_at",
    vel_est = "_vel_est",
    view_factor,
    view_turn_deg,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn roll(k: &Keys, who: &Gd<Object>, salt: i64) -> f64 {
    unit(read(who, &k.seed_value), salt)
}

fn turned(v: Vector3, axis: Vector3, by: f64) -> Vector3 {
    v.rotated(axis, by as f32)
}

/// `unit(seed_value, salt)`: the character's own roll of the dice.
pub(crate) fn roll_of(who: &Gd<Object>, salt: i64) -> f64 {
    KEYS.with(|k| roll(k, who, salt))
}

/// `track_velocity(velocity, now)`: the estimate closes on the truth with `track_lag`.
pub(crate) fn track_velocity(who: &Gd<Object>, velocity: Vector3, now: f64) {
    KEYS.with(|k| {
        let lag: f64 = read(who, &k.track_lag);
        let at: f64 = read(who, &k.vel_at);
        let est = if lag <= 0.0 || at < 0.0 || now - at > 1.0 || now < at {
            velocity
        } else {
            let was: Vector3 = read(who, &k.vel_est);
            was.lerp(velocity, (1.0 - (-(now - at) / lag).exp()) as f32)
        };
        let mut who = who.clone();
        write(&mut who, &k.vel_est, est);
        write(&mut who, &k.vel_at, now);
    });
}

/// `turn_view(current, wanted, delta)`: fast at first, slower as it arrives, a little past a large turn and back.
pub(crate) fn turn_view(
    who: &Gd<Object>,
    current: Vector3,
    wanted: Vector3,
    delta: f64,
) -> Vector3 {
    if current.length_squared() <= 1e-4 {
        return wanted;
    }
    if wanted.length_squared() <= 1e-4 {
        return current;
    }
    KEYS.with(|k| {
        let mut me = who.clone();
        let from = current.normalized();
        let mut to = wanted.normalized();
        let mut over: f64 = read(who, &k.over_amt);
        if over > 0.001 {
            over *= (-3.0 * delta).exp();
            write(&mut me, &k.over_amt, over);
            to = turned(to, read(who, &k.over_axis), over);
        }
        let mut angle = f64::from(from.angle_to(to));
        let was: f64 = read(who, &k.peak_turn);
        let mut peak = was.max(angle);
        if peak >= 0.35 && angle <= peak * 0.15 {
            let overshoot: f64 = read(who, &k.overshoot);
            let axis = from.cross(to);
            if overshoot > 0.0 && over <= 0.001 && axis.length_squared() > 1e-6 {
                let axis = axis.normalized();
                let turns = read::<i64>(who, &k.turns) + 1;
                let amt =
                    peak.min(1.57) * overshoot * (0.15 + 0.25 * roll(k, who, turns * 13 + 0x71));
                write(&mut me, &k.turns, turns);
                write(&mut me, &k.over_axis, axis);
                write(&mut me, &k.over_amt, amt);
                to = turned(to, axis, amt);
            }
            peak = 0.0;
            angle = f64::from(from.angle_to(to));
        }
        let step = (angle * (read::<f64>(who, &k.view_factor) * delta * 8.0).clamp(0.0, 1.0))
            .min(read::<f64>(who, &k.view_turn_deg).to_radians() * delta);
        let there = angle <= 1e-4 || step >= angle;
        if there {
            peak = 0.0;
        }
        if peak != was {
            write(&mut me, &k.peak_turn, peak);
        }
        if there {
            return to;
        }
        let axis = from.cross(to);
        let axis = if axis.length_squared() > 1e-6 {
            axis.normalized()
        } else if from.y.abs() < 0.99 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        turned(from, axis, step)
    })
}

/// `glance_offset(now)`: radians a character looks aside, now and then.
pub(crate) fn glance_offset(who: &Gd<Object>, now: f64) -> f64 {
    const WINDOW: f64 = 4.5;
    KEYS.with(|k| {
        let glance: f64 = read(who, &k.glance);
        if glance <= 0.0 {
            return 0.0;
        }
        let nth = (now / WINDOW).floor();
        let salt = nth as i64 * 7;
        if roll(k, who, salt + 0x61) >= glance {
            return 0.0;
        }
        let hold = 0.8 + 0.8 * roll(k, who, salt + 0x62);
        let from = nth * WINDOW + 1.5 * roll(k, who, salt + 0x63);
        if now < from || now > from + hold {
            return 0.0;
        }
        let side = if roll(k, who, salt + 0x64) < 0.5 {
            1.0
        } else {
            -1.0
        };
        side * (35.0 + 55.0 * roll(k, who, salt + 0x65)).to_radians()
    })
}

/// `effective_reaction(seen)`: seconds before this character reacts to what it saw at `seen`.
pub(crate) fn effective_reaction(who: &Gd<Object>, seen: f64) -> f64 {
    KEYS.with(|k| {
        let time: f64 = read(who, &k.reaction_time);
        let jitter: f64 = read(who, &k.reaction_jitter);
        if time <= 0.0 || jitter <= 0.0 {
            return time;
        }
        let u = roll(k, who, (seen * 1000.0) as i64 + 0x3a1c);
        time * (1.0 + jitter * 1.2 * u * u)
    })
}

pub(crate) fn has_reacted(who: &Gd<Object>, seen: f64, now: f64) -> bool {
    KEYS.with(|k| read::<f64>(who, &k.reaction_time)) <= 0.0
        || now - seen >= effective_reaction(who, seen)
}

/// `hesitation(seen)`: how long it stands still first.
pub(crate) fn hesitation(who: &Gd<Object>, seen: f64) -> f64 {
    KEYS.with(|k| {
        let most: f64 = read(who, &k.hesitate);
        let mine = most * (0.3 + 0.7 * roll(k, who, (seen * 1000.0) as i64 + 0x51ed));
        mine.min(effective_reaction(who, seen))
    })
}

/// `is_hesitating(seen, now)`: whether it still freezes at the sight of its target.
pub(crate) fn is_hesitating(who: &Gd<Object>, seen: f64, now: f64) -> bool {
    KEYS.with(|k| read::<f64>(who, &k.hesitate)) > 0.0 && now - seen < hesitation(who, seen)
}

/// `hurt_turn_delay(salt)`: how long until it looks where it was hurt from.
pub(crate) fn hurt_turn_delay(who: &Gd<Object>, salt: i64) -> f64 {
    KEYS.with(|k| read::<f64>(who, &k.hurt_delay) * (0.6 + 0.8 * roll(k, who, salt + 0x7e11)))
}

/// `strafe_drift(now, period)`: -1..1, the side it strafes to; irregular with `strafe_jitter`.
pub(crate) fn strafe_drift(who: &Gd<Object>, now: f64, period: f64) -> f64 {
    KEYS.with(|k| {
        let base = if (now / period) % 2.0 < 1.0 {
            1.0
        } else {
            -1.0
        };
        let jitter: f64 = read(who, &k.strafe_jitter);
        if jitter <= 0.0 {
            return base;
        }
        let first = roll(k, who, 0x2a) * TAU;
        let second = roll(k, who, 0x2b) * TAU;
        let v = (TAU * now / (2.0 * period) + first).sin()
            + 0.7 * (TAU * now / (3.4 * period) + second).sin();
        let eased = if v == 0.0 {
            0.0
        } else {
            v.signum() * ((v.abs() - 0.25) * 2.0).clamp(0.0, 1.0)
        };
        base + (eased - base) * jitter
    })
}

/// How far a brain with no accuracy at all sprays, degrees.
const MAX_AIM_ERROR_DEG: f64 = 12.0;

/// `aim_point(..)`: where the shot goes, led by its skill and scattered by its accuracy.
pub(crate) fn aim_point(
    who: &Gd<Object>,
    from: Vector3,
    target: Vector3,
    velocity: Vector3,
    travel_speed: f64,
    shot_seed: i64,
) -> Vector3 {
    KEYS.with(|k| {
        let skill: f64 = read(who, &k.aim_skill);
        let mut aim = target;
        if travel_speed > 0.0 && skill > 0.0 {
            let flight = f64::from(from.distance_to(target)) / travel_speed;
            let tracked =
                read::<f64>(who, &k.track_lag) > 0.0 && read::<f64>(who, &k.vel_at) >= 0.0;
            let lead: Vector3 = if tracked {
                read(who, &k.vel_est)
            } else {
                velocity
            };
            aim += lead * (flight * skill) as f32;
        }
        let spread = (MAX_AIM_ERROR_DEG * (1.0 - read::<f64>(who, &k.aim_accuracy))).to_radians();
        let direction = aim - from;
        let distance = f64::from(direction.length());
        if spread <= 0.0 || distance <= 0.001 {
            return aim;
        }
        let direction = direction / distance as f32;
        let up = if direction.dot(Vector3::UP).abs() > 0.99 {
            Vector3::RIGHT
        } else {
            Vector3::UP
        };
        let right = direction.cross(up).normalized();
        let up = right.cross(direction).normalized();
        let angle = roll(k, who, shot_seed) * TAU;
        let radius = roll(k, who, shot_seed ^ 0x5bf0_3635).sqrt() * spread.tan() * distance;
        aim + (right * angle.cos() as f32 + up * angle.sin() as f32) * radius as f32
    })
}

/// `should_fire(seed)`: whether this is a thought it pulls the trigger in.
pub(crate) fn should_fire(who: &Gd<Object>, seed: i64) -> bool {
    KEYS.with(|k| {
        let throttle: f64 = read(who, &k.fire_throttle);
        throttle >= 1.0 || roll(k, who, seed ^ 0x27d4_eb2f) < throttle
    })
}

/// `GSNpcAiCharacter`'s own methods, for script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiCharacter {}

#[godot_api]
impl GSSimNpcAiCharacter {
    #[func]
    fn track_velocity(&self, who: Gd<Object>, velocity: Vector3, now: f64) {
        crate::calls::hit("GSSimNpcAiCharacter.track_velocity");
        track_velocity(&who, velocity, now);
    }

    #[func]
    fn turn_view(&self, who: Gd<Object>, current: Vector3, wanted: Vector3, delta: f64) -> Vector3 {
        crate::calls::hit("GSSimNpcAiCharacter.turn_view");
        turn_view(&who, current, wanted, delta)
    }

    #[func]
    fn glance_offset(&self, who: Gd<Object>, now: f64) -> f64 {
        crate::calls::hit("GSSimNpcAiCharacter.glance_offset");
        glance_offset(&who, now)
    }

    #[func]
    fn effective_reaction(&self, who: Gd<Object>, seen: f64) -> f64 {
        crate::calls::hit("GSSimNpcAiCharacter.effective_reaction");
        effective_reaction(&who, seen)
    }

    #[func]
    fn hesitation(&self, who: Gd<Object>, seen: f64) -> f64 {
        crate::calls::hit("GSSimNpcAiCharacter.hesitation");
        hesitation(&who, seen)
    }

    #[func]
    fn hurt_turn_delay(&self, who: Gd<Object>, salt: i64) -> f64 {
        crate::calls::hit("GSSimNpcAiCharacter.hurt_turn_delay");
        hurt_turn_delay(&who, salt)
    }

    #[func]
    fn strafe_drift(&self, who: Gd<Object>, now: f64, period: f64) -> f64 {
        crate::calls::hit("GSSimNpcAiCharacter.strafe_drift");
        strafe_drift(&who, now, period)
    }

    #[func]
    fn is_hesitating(&self, who: Gd<Object>, seen: f64, now: f64) -> bool {
        crate::calls::hit("GSSimNpcAiCharacter.is_hesitating");
        is_hesitating(&who, seen, now)
    }

    #[func]
    fn aim_point(
        &self,
        who: Gd<Object>,
        from: Vector3,
        target: Vector3,
        velocity: Vector3,
        travel_speed: f64,
        shot_seed: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiCharacter.aim_point");
        aim_point(&who, from, target, velocity, travel_speed, shot_seed)
    }

    #[func]
    fn should_fire(&self, who: Gd<Object>, seed: i64) -> bool {
        crate::calls::hit("GSSimNpcAiCharacter.should_fire");
        should_fire(&who, seed)
    }
}

type Obj = Gd<Object>;

fn duplicate(base: &Obj) -> Option<Obj> {
    base.clone()
        .try_cast::<godot::classes::Resource>()
        .ok()?
        .duplicate_resource_ex()
        .deep_internal()
        .done_or_null()
        .map(|copy| copy.upcast())
}

fn apply(skill: &Obj, base: &Obj) -> Option<Obj> {
    use crate::game_frame::num;
    let mut out = duplicate(base)?;
    let amount = num(skill, "skill");
    let fraction = amount.abs().min(1.);
    if fraction > 0. {
        let mut class = crate::zz_tick::global("GSNpcAiCharacter")?;
        let towards = class
            .call(if amount > 0. { "nightmare" } else { "easy" }, &[])
            .try_to::<Obj>()
            .ok()?;
        for field in [
            "reaction_time",
            "alertness",
            "memory_time",
            "aim_accuracy",
            "aim_skill",
            "view_turn_deg",
            "view_factor",
            "fire_throttle",
            "tactics",
        ] {
            let value = num(base, field);
            let target = num(&towards, field);
            let better = if field == "reaction_time" {
                target < value
            } else {
                target > value
            };
            if better == (amount > 0.) {
                out.set(field, &(value + (target - value) * fraction).to_variant());
            }
        }
    }
    if num(base, "reaction_time") > 0. {
        let value = (num(&out, "reaction_time") * num(skill, "reaction_scale"))
            .max(num(skill, "reaction_min"));
        out.set("reaction_time", &value.to_variant());
    }
    let humanise = num(skill, "humanise");
    out.set(
        "reaction_jitter",
        &(num(base, "reaction_jitter") * humanise).to_variant(),
    );
    for (field, limit) in [
        ("overshoot", 1.),
        ("track_lag", 0.5),
        ("strafe_jitter", 1.),
        ("glance", 1.),
        ("hesitate", 2.),
        ("hurt_delay", 1.),
    ] {
        out.set(
            field,
            &(num(base, field) * humanise).clamp(0., limit).to_variant(),
        );
    }
    Some(out)
}

fn seeded(brain: &mut Obj, npc: Option<&Obj>, base: &Obj) -> Option<Obj> {
    static BRAIN: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_ai_brain.gd", &["_seeded"]);
    if BRAIN.own(brain) != 0 {
        return brain.call("_seeded", vslice![*base]).try_to().ok();
    }
    let seed = npc.map_or(0, |npc| npc.get("seed").to::<i64>());
    if seed == 0 || base.get("seed_value").to::<i64>() > 1 {
        return Some(base.clone());
    }
    static CHARACTER: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_ai_character.gd", &["with_seed"]);
    if !CHARACTER.extends(base) || CHARACTER.own(base) != 0 {
        return base.clone().call("with_seed", vslice![seed]).try_to().ok();
    }
    let mut copy = duplicate(base)?;
    copy.set("seed_value", &seed.to_variant());
    Some(copy)
}

pub(super) fn refresh(brain: &Obj) {
    use crate::game_frame::{num, obj};
    let mut me = brain.clone();
    let mut skill = obj(brain, "skill");
    if skill.is_none()
        && let Some(director) = obj(brain, "director")
        && director.has_meta("gs_npc_ai_skill")
    {
        skill = director.get_meta("gs_npc_ai_skill").try_to().ok();
        me.set("skill", &skill.to_variant());
    }
    let revision = skill
        .as_ref()
        .map_or(0, |skill| skill.get("revision").to::<i64>());
    let changed = brain.get("character") != brain.get("_applied");
    if !changed && revision == brain.get("_skill_revision").to::<i64>() {
        return;
    }
    let npc = obj(brain, "npc");
    let base = if changed {
        let base = obj(brain, "character").and_then(|base| seeded(&mut me, npc.as_ref(), &base));
        me.set("base_character", &base.to_variant());
        base
    } else {
        obj(brain, "base_character")
    };
    me.set("_skill_revision", &revision.to_variant());
    let current = if let (Some(mut skill), Some(base)) = (skill, base.as_ref()) {
        static SKILL: crate::stock::Stock =
            crate::stock::Stock::new("gs_npc_ai_skill.gd", &["apply"]);
        if SKILL.extends(&skill) && SKILL.own(&skill) == 0 {
            apply(&skill, base)
        } else {
            skill.call("apply", vslice![*base]).try_to().ok()
        }
    } else {
        base
    };
    me.set("character", &current.to_variant());
    me.set("_applied", &current.to_variant());
    if let Some(mut context) = obj(brain, "context") {
        context.set("character", &current.to_variant());
    }
    if let Some(mut npc) = npc {
        npc.set(
            "sight_scale",
            &current
                .map_or(1., |character| num(&character, "alertness"))
                .to_variant(),
        );
    }
}

#[godot_api(secondary)]
impl GSSimNpcAiCharacter {
    #[func]
    fn apply_skill(skill: Obj, base: Obj) -> Option<Obj> {
        apply(&skill, &base)
    }
    #[func]
    fn refresh_brain(brain: Obj) {
        refresh(&brain);
    }
}
