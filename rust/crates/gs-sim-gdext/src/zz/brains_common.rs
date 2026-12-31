//! `ZzCommonBrain`: a common zombie idles, is woken, searches, chases and follows a lure.

use std::f64::consts::TAU;

use godot::prelude::*;
use gs_sim_zombie::{decide, kind, steer::unit};

use super::brains::{FLAG_BURNING, SPACING, Z, anim, flat, flat_gap};
use crate::gs_npc_ai::{character, leaves, tactics};
use crate::names::{held, read, write};
use crate::zombie::{Hunter, gv};

/// The states by `kind`'s numbers.
const STATES: [&str; 5] = ["idle", "alert", "investigate", "chase", "lure"];

const STAND: i64 = 0;
const SIT: i64 = 1;
const FEED: i64 = 2;
const MILL: i64 = 3;
const SHAMBLE: i64 = 4;
/// How far a common sees by what it idles at, against a chasing one's `ALERT_SIGHT`.
const IDLE_SIGHT: [f64; 5] = [0.5, 0.38, 0.3, 0.5, 0.55];
const ALERT_SIGHT: f64 = 1.4;

/// What wakes a common that has no target yet: a wound or the sound of fighting.
const STARTLES: i64 = (1 << 4) | (1 << 7);

/// How long a common pushes against something before it hops (s), and how many hops before it is moved.
const STUCK_SECONDS: f64 = 1.2;
const HOPS_BEFORE_NUDGE: i64 = 2;

fn set_sight(z: &Z, scale: f64) {
    if let Some(mut character) = held::<Object>(&z.b, &z.k.character) {
        write(&mut character, &z.k.alertness, scale.clamp(0.1, 2.0));
    }
    write(&mut z.npc.clone(), &z.k.sight_scale, scale);
}

fn enter(z: &Z, state: i64) {
    if let Some(name) = usize::try_from(state).ok().and_then(|at| STATES.get(at)) {
        z.go(name);
    }
}

pub(crate) fn wake(brain: &Gd<Object>, who: &StringName, at: Vector3) -> bool {
    static COMMON: crate::stock::Stock =
        crate::stock::Stock::new("zz_common_brain.gd", &["wake", "now"]);
    if !COMMON.extends(brain) || COMMON.own(brain) != 0 {
        return false;
    }
    super::brains::KEYS.with(|keys| {
        let Some(z) = Z::of(keys, brain) else {
            return false;
        };
        if matches!(z.state().to_string().as_str(), "idle" | "investigate") {
            z.put(&keys.alert_target, who.clone());
            z.put(&keys.alert_noise, at);
            z.put(&keys.woken_at, z.now());
        }
        true
    })
}

pub(crate) fn clear_lure(brain: &mut Gd<Object>) -> bool {
    static COMMON: crate::stock::Stock =
        crate::stock::Stock::new("zz_common_brain.gd", &["lure_to"]);
    static PACK: crate::stock::Stock = crate::stock::Stock::new("zz_pack_brains.gd", &["lure_to"]);
    if super::pack_brain::wrapper(brain).is_some()
        || (COMMON.extends(brain) && COMMON.own(brain) == 0)
        || (PACK.extends(brain) && PACK.own(brain) == 0)
    {
        brain.set("lure", &Vector3::INF.to_variant());
        return true;
    }
    false
}

pub(crate) fn force_target(brain: &Gd<Object>, id: &StringName) -> bool {
    super::brains::KEYS.with(|keys| {
        let Some(z) = Z::of(keys, brain) else {
            return false;
        };
        z.put(&keys.forced, id.clone());
        if matches!(
            z.state().to_string().as_str(),
            "idle" | "investigate" | "lure"
        ) {
            begin_alert(&z, id, Vector3::INF, 0.15);
        }
        true
    })
}

pub(crate) fn lure(brain: &Gd<Object>, at: Vector3) -> bool {
    super::brains::KEYS.with(|keys| {
        let Some(z) = Z::of(keys, brain) else {
            return false;
        };
        z.put(&keys.lure, at);
        z.go("lure");
        set_sight(&z, ALERT_SIGHT);
        true
    })
}

pub(super) fn decide(z: &Z) {
    let k = z.k;
    let state = z.state();
    let Some(mut state) = STATES
        .iter()
        .position(|name| state == *name)
        .map(|at| at as i64)
    else {
        return;
    };
    let lure: Vector3 = z.get(&k.lure);
    let mut c = 0;
    if lure != Vector3::INF {
        c |= kind::C_LURE;
    }
    if !z.get::<StringName>(&k.forced).is_empty() {
        c |= kind::C_FORCED;
    }
    if kind::pre(state, c) >= 0 {
        z.go("lure");
        state = kind::LURE;
    }
    match state {
        kind::IDLE => idling(z, c),
        kind::ALERT => alerted(z, c),
        kind::INVESTIGATE => investigating(z, c),
        kind::CHASE => {
            set_sight(z, ALERT_SIGHT);
            let ok = chase(z);
            let next = kind::after_chase(ok, !ok && tactics::remembers(&z.b)) & 255;
            if next == kind::INVESTIGATE {
                z.go("investigate");
            } else if next == kind::IDLE {
                settle(z, SHAMBLE);
            }
        }
        _ => luring(z, c, lure),
    }
}

/// Back to idling where it stands.
fn settle(z: &Z, idle: i64) {
    z.put(&z.k.home, z.here());
    z.put(&z.k.idle_kind, idle);
    z.go("idle");
}

fn idling(z: &Z, mut c: i64) {
    let k = z.k;
    idle(z);
    let now = z.now();
    let woken: f64 = z.get(&k.woken_at);
    if woken != f64::INFINITY && now >= woken {
        c |= kind::C_WOKEN;
    } else if c & kind::C_FORCED == 0 {
        if crate::gs_npc_ai::npc::has_target(&z.npc) && has_reacted(z, now) {
            c |= kind::C_REACTED;
        } else if held::<Object>(&z.b, &k.context)
            .and_then(|context| held::<Object>(&context, &k.conditions))
            .is_some_and(|heard| read::<i64>(&heard, &k.bits) & STARTLES != 0)
        {
            c |= kind::C_HEARD;
        }
    }
    let nobody = StringName::default();
    match kind::step(kind::IDLE, c) >> 8 {
        kind::A_BEGIN_WOKEN => {
            z.put(&k.woken_at, f64::INFINITY);
            begin_alert(z, &z.get(&k.alert_target), z.get(&k.alert_noise), 0.0);
        }
        kind::A_BEGIN_FORCED => begin_alert(z, &z.get(&k.forced), Vector3::INF, 0.1),
        kind::A_BEGIN_TARGET => begin_alert(z, &z.target(), Vector3::INF, 0.0),
        kind::A_BEGIN_HEARD => {
            let heard = tactics::last_seen(&z.b);
            let at = if heard == tactics::NOWHERE {
                z.here()
            } else {
                heard
            };
            begin_alert(z, &nobody, at, 0.0);
        }
        _ => {}
    }
}

pub(super) fn has_reacted(z: &Z, now: f64) -> bool {
    held::<Object>(&z.b, &z.k.character)
        .is_none_or(|who| character::has_reacted(&who, read(&z.npc, &z.k.target_since), now))
}

fn alerted(z: &Z, mut c: i64) {
    let k = z.k;
    z.halt();
    z.anim(anim::RAGE);
    let target: StringName = z.get(&k.alert_target);
    let look = if target.is_empty() {
        z.get(&k.alert_noise)
    } else {
        z.survivor_at(&target)
    };
    if look != Vector3::INF {
        z.face(look - z.here());
    }
    if z.in_state_for() >= z.get::<f64>(&k.alert_for) {
        c |= kind::C_ALERT_DONE;
        if !z.quarry().is_empty() {
            c |= kind::C_QUARRY;
        }
        if !target.is_empty() {
            c |= kind::C_ALERT_TARGET;
        }
    }
    let next = kind::step(kind::ALERT, c);
    if next >> 8 == kind::A_ALERT_FORCE {
        z.put(&k.forced, target);
    }
    if next & 255 != kind::ALERT {
        enter(z, next & 255);
    }
}

fn investigating(z: &Z, mut c: i64) {
    let k = z.k;
    if !z.quarry().is_empty() {
        c |= kind::C_QUARRY;
    }
    let next = kind::step(kind::INVESTIGATE, c);
    if next >> 8 != kind::A_SEARCH {
        enter(z, next & 255);
        return;
    }
    let speed = z.tune("walk_speed", 1.1) * 3.5 * z.get::<f64>(&k.pace);
    let running = held::<Object>(&z.b, &k.context).is_some_and(|context| {
        tactics::search_for(&z.b, &context, speed, SPACING) == tactics::RUNNING
    });
    if kind::after_search(running) & 255 == kind::IDLE {
        settle(z, MILL);
        set_sight(z, IDLE_SIGHT[STAND as usize]);
        return;
    }
    z.anim(if z.wish().length() > 2.0 {
        anim::RUN
    } else {
        anim::IDLE
    });
    unstick(z, z.here());
}

fn luring(z: &Z, mut c: i64, lure: Vector3) {
    set_sight(z, ALERT_SIGHT);
    if lure == Vector3::INF {
        if !z.quarry().is_empty() {
            c |= kind::C_QUARRY;
        }
    } else {
        let near = |id: StringName| {
            let at = z.survivor_at(&id);
            at != Vector3::INF && at.distance_to(z.here()) < 3.0
        };
        if c & kind::C_FORCED != 0 || near(z.target()) {
            c |= kind::C_TARGET_NEAR;
        } else if flat_gap(z.here(), lure) > z.get::<f64>(&z.k.ring) {
            c |= kind::C_OUT_OF_RING;
        } else if !z.quarry().is_empty() {
            c |= kind::C_QUARRY;
        }
    }
    let next = kind::step(kind::LURE, c);
    match next >> 8 {
        kind::A_LURE_GO => {
            z.go_to(lure, chase_speed(z) * z.get::<f64>(&z.k.pace), 1.0);
            z.anim(anim::RUN);
            unstick(z, lure);
        }
        kind::A_LURE_HOLD => {
            z.halt();
            z.face(lure - z.here());
            z.anim(anim::RAGE);
        }
        _ => enter(z, next & 255),
    }
}

pub(super) fn begin_alert(z: &Z, who: &StringName, noise: Vector3, extra: f64) {
    let k = z.k;
    z.put(&k.alert_target, who.clone());
    z.put(&k.alert_noise, noise);
    z.put(&k.alert_for, z.get::<f64>(&k.alert_for) + extra);
    z.go("alert");
    set_sight(z, ALERT_SIGHT);
    let at = if noise == Vector3::INF {
        z.here()
    } else {
        noise
    };
    if let Some(mut horde) = z.horde.clone() {
        #[cfg(all(feature = "npc_director", feature = "senses"))]
        crate::zz_horde_tick::alerts::spread(&mut horde, &z.npc, who, at);
        #[cfg(not(all(feature = "npc_director", feature = "senses")))]
        horde.call(&k.spread_alert, vslice![z.npc, who, at]);
    }
}

fn chase_speed(z: &Z) -> f64 {
    let Some(brains) = z.brains() else {
        return z.move_speed();
    };
    let brains = brains.bind();
    let rules = brains.rules();
    if z.get::<f64>(&z.k.runner_roll) < rules.runner_fraction {
        rules.run_speed
    } else {
        rules.walk_speed
    }
}

/// After its quarry, or the nearest survivor of its plan; false when there is nobody to chase.
fn chase(z: &Z) -> bool {
    let k = z.k;
    let (Some(brains), Some(body)) = (z.brains(), &z.body) else {
        return false;
    };
    let forced: StringName = z.get(&k.forced);
    let target = z.target();
    let here = z.here();
    let ring: f64 = z.get(&k.ring);
    let decision = brains.bind().chase(&Hunter {
        forced: &forced,
        target: &target,
        pace: z.get(&k.pace),
        roll: z.get(&k.runner_roll),
        reach: z.tune("reach", 1.55),
        ring,
        burning: read::<i64>(body, &k.flags) & FLAG_BURNING != 0,
        crawler: read::<StringName>(body, &k.kind) == "crawler",
        swinging: z.swinging(),
        here,
    });
    let plan = &decision.plan;
    if plan.dropped {
        z.put(&k.forced, StringName::default());
    }
    if plan.code < 0 {
        return false;
    }
    let victim = if plan.code == gs_sim_zombie::FORCED {
        forced
    } else {
        target
    };
    let at = gv(plan.at);
    if !decision.ask || tactics::claim_attack_slot(&z.b) {
        match decision.act {
            decide::ACT_HIT => {
                z.halt();
                z.face(at - here);
                if !z.swinging() {
                    z.swing_at(&victim);
                }
            }
            decide::ACT_CHASE => {
                z.chase_to(at, plan.speed, SPACING);
                z.anim(anim::RUN);
            }
            _ => z.go_to(at, plan.speed * 0.35, SPACING),
        }
    } else {
        if let Some(context) = held::<Object>(&z.b, &k.context) {
            leaves::ring_round(&z.b, &context, plan.speed, ring, SPACING);
        }
        z.anim(if z.wish().length() > 1.5 {
            anim::RUN
        } else {
            anim::IDLE
        });
    }
    unstick(z, at);
    true
}

/// Hops over what holds a walking common up, and has it moved when hops do not help.
fn unstick(z: &Z, toward: Vector3) {
    let k = z.k;
    let Some(mut body) = z.body.clone() else {
        return;
    };
    let wish = z.wish();
    if wish.length() < 1.0
        || !body
            .clone()
            .try_cast::<godot::classes::CharacterBody3D>()
            .is_ok_and(|body| body.is_on_floor())
    {
        z.put(&k.stuck_at, Vector3::INF);
        return;
    }
    let here = z.here();
    let now = z.now();
    let stuck_at: Vector3 = z.get(&k.stuck_at);
    if stuck_at == Vector3::INF || here.distance_to(stuck_at) > 0.6 {
        let last: Vector3 = z.get(&k.last_hop_at);
        if stuck_at == Vector3::INF && (last == Vector3::INF || here.distance_to(last) > 1.5) {
            z.put(&k.hops, 0i64);
        }
        z.put(&k.stuck_at, here);
        z.put(&k.stuck_since, now);
        return;
    }
    if now - z.get::<f64>(&k.stuck_since) < STUCK_SECONDS {
        return;
    }
    let forward = flat(if wish.length() > 0.1 {
        wish
    } else {
        toward - here
    });
    let hops = z.get::<i64>(&k.hops) + 1;
    z.put(&k.hops, hops);
    z.put(&k.last_hop_at, here);
    z.put(&k.stuck_at, Vector3::INF);
    if hops > HOPS_BEFORE_NUDGE && z.nudge(forward) {
        z.note_unstick("hop nudge");
        z.put(&k.hops, 0i64);
        return;
    }
    z.note_unstick(&format!("hop {hops}"));
    let leap =
        forward.try_normalized().unwrap_or(Vector3::ZERO) * 3.0 + Vector3::new(0.0, 7.0, 0.0);
    launch(&mut body.upcast(), leap);
    z.anim(anim::LEAP);
}

pub(crate) fn launch(body: &mut Gd<Object>, leap: Vector3) {
    static BODY: crate::stock::Stock = crate::stock::Stock::new("zz_zombie_body.gd", &["leap"]);
    if !BODY.extends(body) || BODY.own(body) != 0 {
        body.call("leap", vslice![leap]);
        return;
    }
    body.set("climb_top", &f64::NEG_INFINITY.to_variant());
    body.set("ticks_since_leap", &0i64.to_variant());
    body.set("flying", &true.to_variant());
    body.set("velocity", &leap.to_variant());
    body.set("wish", &Vector3::ZERO.to_variant());
}

fn idle(z: &Z) {
    let k = z.k;
    let idle: i64 = z.get(&k.idle_kind);
    let wander = match idle {
        MILL => 5.0,
        SHAMBLE => 14.0,
        _ => {
            z.halt();
            z.anim(match idle {
                SIT => anim::SIT,
                FEED => anim::FEED,
                _ => anim::IDLE,
            });
            return;
        }
    };
    let now = z.now();
    let mut goal: Vector3 = z.get(&k.mill_goal);
    if goal == Vector3::INF || flat_gap(z.here(), goal) < 0.8 {
        let seed: i64 = read(&z.npc, &k.seed);
        if goal != Vector3::INF {
            let rest = 1.5 + (6.0 - 1.5) * unit(seed, (now * 10.0) as i64);
            z.put(&k.mill_wait_until, now + rest);
        }
        let angle = unit(seed, (now * 3.0) as i64 + 77) * TAU;
        let far = 1.5 + (wander - 1.5) * unit(seed, (now * 5.0) as i64 + 91);
        let off = Vector3::new((angle.cos() * far) as f32, 0.0, (angle.sin() * far) as f32);
        goal = z.snap_to_nav(z.get::<Vector3>(&k.home) + off);
        z.put(&k.mill_goal, goal);
    }
    if now < z.get::<f64>(&k.mill_wait_until) {
        z.halt();
        z.anim(anim::IDLE);
        return;
    }
    z.go_to(goal, z.tune("walk_speed", 1.1) * z.get::<f64>(&k.pace), 1.2);
    z.anim(anim::SHAMBLE);
}
