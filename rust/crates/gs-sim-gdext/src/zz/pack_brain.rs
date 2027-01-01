//! `GSSimZzPackBrain`: what game-zombie-zone's generated pack brain (`zz_pack_brains.gd`) does around the pack's own
//! think and leap: stagger, the forced target, the lure, the gait and barricade bashing. A pack brain that declares
//! `_ticklure` or `_bash_if_barred` itself is still asked.
//!
//! The generated script's methods only forward here. The native callers of those methods know a generated brain by
//! its path ([`wrapper`]) and come straight here, without going through the script.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use godot::classes::{Node, Node3D};
use godot::prelude::*;

use super::brains::{KEYS, Z, anim};
use crate::any_dict;
use crate::gs_npc_ai::{motion, npc, think};
use crate::names::{held, names, read, write};

names!(PackKeys {
    add_bleed = "_add_bleed",
    action,
    anim,
    bash_if_barred = "_bash_if_barred",
    body = "_body",
    cfg,
    context,
    cruise_on = "_cruise_on",
    current,
    elapsed,
    forced = "_forced",
    go_to,
    has_target,
    hit = "_hit",
    hit_victims = "_hit_victims",
    impulse_to = "_impulse_to",
    land,
    landed = "_landed",
    leap,
    locked_dir = "_locked_dir",
    locked_target = "_locked_target",
    lure,
    machine,
    node,
    now,
    pack_body = "_pack_body",
    pounce,
    scale = "_scale",
    set_action = "_set_action",
    shove,
    speed_scale,
    stagger_until = "_stagger_until",
    survivor_alive,
    target_position,
    targets_within = "_targets_within",
    tick_bleeds = "_tick_bleeds",
    ticklure = "_ticklure",
    wish,
});

thread_local! {
    static PACK: PackKeys = PackKeys::default();
}

/// Where the generated brains are written (`ZzPackBrains.DIR`).
const WRAPPERS: &str = "user://zz_pack_brains/";
/// `ZhmPose.Anim.LEAP`.
const LEAP_POSE: i64 = 11;

/// What a brain's script is: `None` not generated, else whether the pack brain under it thinks in its own
/// `_npc_think`. Shared: a hosted server's tick may run on another thread.
static SCRIPTS: LazyLock<Mutex<HashMap<i64, Option<bool>>>> = LazyLock::new(Mutex::default);

pub(crate) fn wrapper(brain: &Gd<Object>) -> Option<bool> {
    let script = brain.get_script()?;
    let id = script.instance_id().to_i64();
    if let Some(known) = SCRIPTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id)
    {
        return *known;
    }
    let found = script
        .get_path()
        .to_string()
        .starts_with(WRAPPERS)
        .then(|| {
            script
                .get_base_script()
                .is_some_and(think::script_thinks_itself)
        });
    SCRIPTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(id, found);
    found
}

/// A lured monster stops this far from the lure's point.
const LURE_RING: f32 = 3.0;

/// The thought ends here.
const STOP: i64 = 0;
/// The lure was followed: only the body is left to do.
const FINISH: i64 = 1;
/// The pack's own brain thinks, then the body.
const THINK: i64 = 2;

fn number(d: &VarDictionary, key: &str, fallback: f64) -> f64 {
    d.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(fallback)
}

fn now(k: &PackKeys, brain: &Gd<Object>) -> Option<f64> {
    held::<Object>(brain, &k.context).map(|context| read(&context, &k.now))
}

/// Told of a lure, and no survivor to hunt.
fn luring(k: &PackKeys, brain: &Gd<Object>, npc: Option<&Gd<Object>>) -> bool {
    let lure: Vector3 = brain.get(&k.lure).try_to().unwrap_or(Vector3::INF);
    let forced: StringName = read(brain, &k.forced);
    lure != Vector3::INF && forced.is_empty() && npc.is_some_and(|npc| !npc::has_target(npc))
}

/// The survivor it was told to hunt stays its target while they live; once they are gone it forgets.
fn keep_forced(k: &PackKeys, z: &Z) {
    let forced: StringName = read(&z.b, &k.forced);
    if forced.is_empty() {
        return;
    }
    static HORDE: crate::stock::Stock =
        crate::stock::Stock::new("zz_horde.gd", &["survivor_alive"]);
    let alive = if z
        .horde
        .as_ref()
        .is_some_and(|horde| HORDE.extends(horde) && HORDE.own(horde) == 0)
    {
        z.survivor_is(&forced, "alive")
    } else {
        z.ask(&k.survivor_alive, vslice![forced]).booleanize()
    };
    if !alive {
        write(&mut z.b.clone(), &k.forced, StringName::default());
        return;
    }
    KEYS.with(|zk| {
        if let Some(mut npc) = held::<Object>(&z.b, &zk.npc) {
            write(&mut npc, &zk.target_id, forced);
        }
    });
}

/// Goes to the lure and stands there.
fn follow_lure(k: &PackKeys, z: &Z, delta: f64) {
    let brain = &z.b;
    if brain.has_method(&k.ticklure) {
        brain.clone().call(&k.ticklure, &[delta.to_variant()]);
        return;
    }
    let lure: Vector3 = brain.get(&k.lure).try_to().unwrap_or(Vector3::INF);
    let here = z.here();
    if Vector2::new(lure.x - here.x, lure.z - here.z).length() <= LURE_RING {
        motion::halt(brain);
        return;
    }
    let cfg: VarDictionary = read(brain, &k.cfg);
    motion::steer_along_path(
        brain,
        lure,
        number(&cfg, "walk_speed", 3.0) * lured_scale(k, brain),
        delta,
    );
}

/// The brain's `_scale(&"speed_scale")`, 1 for a brain without one.
fn lured_scale(k: &PackKeys, brain: &Gd<Object>) -> f64 {
    if !brain.has_method(&k.scale) {
        return 1.0;
    }
    if !crate::pack_factor::stock_brain(brain) {
        let with = [k.speed_scale.to_variant()];
        return brain
            .clone()
            .call(&k.scale, &with)
            .try_to_relaxed()
            .unwrap_or(1.0);
    }
    let adapter = held::<Object>(brain, &k.pack_body).or_else(|| {
        brain
            .clone()
            .call(&k.body, &[])
            .try_to::<Option<Gd<Object>>>()
            .ok()
            .flatten()
    });
    let Some(mut adapter) = adapter else {
        return 1.0;
    };
    if let Some(factor) = crate::pack_factor::of_adapter(&adapter, &k.speed_scale) {
        return factor;
    }
    if !adapter.has_method(&k.speed_scale) {
        return 1.0;
    }
    adapter
        .call(&k.speed_scale, &[])
        .try_to_relaxed()
        .unwrap_or(1.0)
}

/// With no pose asked for, the gait the body is moving at.
fn apply_gait(k: &PackKeys, z: &Z) {
    let brain = &z.b;
    let adapter = held::<Object>(brain, &k.pack_body).or_else(|| {
        brain
            .clone()
            .call(&k.body, &[])
            .try_to::<Option<Gd<Object>>>()
            .ok()
            .flatten()
    });
    let Some(adapter) = adapter else {
        return;
    };
    if read::<i64>(&adapter, &k.action) >= 0 {
        return;
    }
    let speed = z.wish().length();
    z.anim(if speed < 0.4 {
        anim::IDLE
    } else if speed > 5.0 {
        anim::RUN
    } else {
        anim::WALK
    });
}

fn state(k: &PackKeys, mut machine: Gd<Object>) -> StringName {
    static MACHINE: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_ai_machine.gd", &["current"]);
    if MACHINE.extends(&machine) && MACHINE.own(&machine) == 0 {
        machine.get("_current").to()
    } else {
        machine.call(&k.current, &[]).try_to().unwrap_or_default()
    }
}

/// Pressed against a barricade, stop, face it and tear at it.
fn bash_if_barred(k: &PackKeys, z: &Z, delta: f64) {
    let brain = &z.b;
    if brain.has_method(&k.bash_if_barred) {
        brain.clone().call(&k.bash_if_barred, &[delta.to_variant()]);
        return;
    }
    let hunting = held::<Object>(brain, &k.machine).is_some_and(|machine| {
        let state = state(k, machine);
        state == "hunt" || state == "idle"
    });
    if hunting {
        z.bash_if_barred(delta);
    } else {
        KEYS.with(|zk| {
            if z.get::<bool>(&zk.bashing) {
                z.put(&zk.bashing, false);
            }
        });
    }
}

/// Before the pack's own think: [`STOP`], [`FINISH`] or [`THINK`].
fn begin_here(brain: &Gd<Object>, delta: f64) -> i64 {
    PACK.with(|k| {
        KEYS.with(|zk| {
            let Some(z) = Z::of(zk, brain) else {
                return STOP;
            };
            if now(k, brain).is_some_and(|now| now < read::<f64>(brain, &k.stagger_until)) {
                halt_here(k, brain);
                return STOP;
            }
            keep_forced(k, &z);
            let npc = held::<Object>(brain, &zk.npc);
            if !luring(k, brain, npc.as_ref()) {
                return THINK;
            }
            follow_lure(k, &z, delta);
            FINISH
        })
    })
}

/// After the think: the gait, then a barricade in the way.
fn finish_here(brain: &Gd<Object>, delta: f64) {
    PACK.with(|k| {
        KEYS.with(|zk| {
            let Some(z) = Z::of(zk, brain) else {
                return;
            };
            apply_gait(k, &z);
            if npc::is_alive(&z.npc) {
                bash_if_barred(k, &z, delta);
            }
        });
    });
}

fn halt_here(k: &PackKeys, brain: &Gd<Object>) {
    write(&mut brain.clone(), &k.cruise_on, false);
    let body = KEYS
        .with(|zk| held::<Object>(brain, &zk.npc))
        .and_then(|npc| held::<Object>(&npc, &k.node));
    if let Some(mut body) = body {
        write(&mut body, &k.wish, Vector3::ZERO);
    }
}

fn steer_here(k: &PackKeys, brain: &Gd<Object>, to: Vector3, speed: f64) {
    let Some(npc) = KEYS
        .with(|zk| held::<Object>(brain, &zk.npc))
        .filter(npc::is_alive)
    else {
        return;
    };
    let mut direction = to - npc::position(&npc);
    direction.y = 0.0;
    if direction.length() < 0.001 {
        return;
    }
    let Some(mut body) = held::<Object>(&npc, &k.node) else {
        return;
    };
    let direction = direction.normalized();
    write(&mut body, &k.wish, direction * speed as f32);
    motion::face(brain, direction);
}

/// The game's pounce on the wrapped body: flies until it is down, hits who is near, lands. `bleed` ticks the wounds.
fn leap_here(brain: &Gd<Object>, bleed: impl FnOnce()) {
    PACK.with(|k| {
        let Some(npc) = KEYS.with(|zk| held::<Object>(brain, &zk.npc)) else {
            return;
        };
        let Some(body) = held::<Object>(&npc, &k.node) else {
            return;
        };
        let mut b = brain.clone();
        motion::face(brain, read::<Vector3>(brain, &k.locked_dir));
        bleed();
        let (Some(context), Some(mut machine)) = (
            held::<Object>(brain, &k.context),
            held::<Object>(brain, &k.machine),
        ) else {
            return;
        };
        let at: f64 = read(&context, &k.now);
        static MACHINE: crate::stock::Stock =
            crate::stock::Stock::new("gs_npc_ai_machine.gd", &["elapsed"]);
        let elapsed = if MACHINE.extends(&machine) && MACHINE.own(&machine) == 0 {
            at - machine.get("_entered_at").to::<f64>()
        } else {
            machine
                .call(&k.elapsed, vslice![at])
                .try_to_relaxed()
                .unwrap_or_default()
        };
        let flying = KEYS.with(|zk| read::<bool>(&body, &zk.flying));
        if elapsed < 0.12 || flying {
            return;
        }
        if !read::<bool>(brain, &k.landed) {
            write(&mut b, &k.landed, true);
            let cfg: VarDictionary = read(brain, &k.cfg);
            let pounce: VarDictionary = cfg
                .get("pounce")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default();
            let radius = number(&pounce, "hit_radius", 1.8);
            let damage = number(&pounce, "damage", 24.0);
            #[cfg(all(feature = "npc_ai_think", feature = "creature"))]
            let landed = crate::zhm::monster::pack_landing(&b, radius, damage);
            #[cfg(not(all(feature = "npc_ai_think", feature = "creature")))]
            let landed = false;
            if !landed {
                let near: AnyArray = b
                    .call(&k.targets_within, &[radius.to_variant()])
                    .try_to()
                    .unwrap_or_else(|_| VarArray::new().upcast_any_array());
                for row in near.iter_shared() {
                    let row = any_dict::element(&row);
                    let id = row.get("id").unwrap_or_default();
                    let position = row.get("position").unwrap_or_default();
                    let push = b.call(&k.impulse_to, &[position, 3.0.to_variant()]);
                    b.call(
                        &k.hit,
                        &[id.clone(), damage.to_variant(), k.pounce.to_variant(), push],
                    );
                    b.call(&k.add_bleed, &[id]);
                }
            }
        }
        #[cfg(feature = "npc_ai_tree")]
        crate::gs_npc_ai::machine::go_to(machine, &context, &k.land);
        #[cfg(not(feature = "npc_ai_tree"))]
        machine.call(&k.go_to, &[context.to_variant(), k.land.to_variant()]);
    });
}

/// The generated `halt`; false for any other brain.
pub(crate) fn halt(brain: &Gd<Object>) -> bool {
    if wrapper(brain).is_none() {
        return false;
    }
    PACK.with(|k| halt_here(k, brain));
    true
}

/// The generated `steer_toward`; false for any other brain.
pub(crate) fn steer_toward(brain: &Gd<Object>, to: Vector3, speed: f64) -> bool {
    if wrapper(brain).is_none() {
        return false;
    }
    PACK.with(|k| steer_here(k, brain, to, speed));
    true
}

/// A generated brain's body adapter, once its `_body()` has made it.
pub(crate) fn body(brain: &Gd<Object>) -> Option<Gd<Node>> {
    wrapper(brain)?;
    PACK.with(|k| held::<Node>(brain, &k.pack_body))
}

/// Start the generated wrapper’s leap when it owns the body.
pub(crate) fn launch(brain: &Gd<Object>) -> bool {
    if wrapper(brain).is_none() {
        return false;
    }
    GSSimZzPackBrain {}.enter_leap(brain.clone());
    true
}

/// The generated `_tick_leap`; false for any other brain.
pub(crate) fn leap(brain: &Gd<Object>, bleed: impl FnOnce()) -> bool {
    if wrapper(brain).is_none() {
        return false;
    }
    leap_here(brain, bleed);
    true
}

/// The generated `_npc_think`; false for any other brain, and for one whose pack brain thinks in its own
/// `_npc_think` (the script's `super` reaches that).
pub(crate) fn turn(brain: &Gd<Object>, delta: f64) -> bool {
    if wrapper(brain) != Some(false) {
        return false;
    }
    let step = begin_here(brain, delta);
    if step == THINK {
        think::run(brain, delta);
    }
    if step != STOP {
        finish_here(brain, delta);
    }
    true
}

/// The server half of a pack brain's thought and leap; one serves every monster.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzPackBrain {}

#[godot_api]
impl GSSimZzPackBrain {
    /// Before the pack's own think: 0 the thought is over, 1 call [method finish], 2 think and then finish.
    #[func]
    fn begin(&self, brain: Gd<Object>, delta: f64) -> i64 {
        crate::calls::hit("GSSimZzPackBrain.begin");
        begin_here(&brain, delta)
    }

    /// After the think: the gait, then a barricade in the way.
    #[func]
    fn finish(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzPackBrain.finish");
        finish_here(&brain, delta);
    }

    /// What the game reads of the brain: hunting is chasing, and going to a lure is `lure`.
    #[func]
    fn state_of(&self, brain: Gd<Object>) -> StringName {
        crate::calls::hit("GSSimZzPackBrain.state_of");
        PACK.with(|k| {
            let npc = KEYS.with(|zk| held::<Object>(&brain, &zk.npc));
            if luring(k, &brain, npc.as_ref()) {
                return StringName::from("lure");
            }
            let state: StringName = held::<Object>(&brain, &k.machine)
                .map(|machine| state(k, machine))
                .unwrap_or_default();
            if state == "hunt" {
                StringName::from("chase")
            } else {
                state
            }
        })
    }

    /// `_tick_leap`, for a script that calls it itself.
    #[func]
    fn leap(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimZzPackBrain.leap");
        PACK.with(|k| {
            let mut b = brain.clone();
            leap_here(&brain, move || {
                b.call(&k.tick_bleeds, &[]);
            });
        });
    }

    /// `halt`.
    #[func]
    fn halt(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimZzPackBrain.halt");
        PACK.with(|k| halt_here(k, &brain));
    }

    /// `steer_toward`.
    #[func]
    fn steer_toward(&self, brain: Gd<Object>, to: Vector3, speed: f64) {
        crate::calls::hit("GSSimZzPackBrain.steer_toward");
        PACK.with(|k| steer_here(k, &brain, to, speed));
    }

    /// The horde's shove or blast: knocked back, and it does not act for the length.
    #[func]
    pub(crate) fn stagger(
        &self,
        brain: Gd<Object>,
        direction: Vector3,
        seconds: f64,
        strength: f64,
    ) {
        crate::calls::hit("GSSimZzPackBrain.stagger");
        PACK.with(|k| {
            let npc = KEYS.with(|zk| held::<Object>(&brain, &zk.npc));
            let Some(mut body) = npc.and_then(|npc| held::<Object>(&npc, &k.node)) else {
                return;
            };
            let until = now(k, &brain).unwrap_or(0.0) + seconds.min(1.5);
            let until = read::<f64>(&brain, &k.stagger_until).max(until);
            write(&mut brain.clone(), &k.stagger_until, until);
            let flat = Vector3::new(direction.x, 0.0, direction.z);
            let push = flat.try_normalized().unwrap_or(Vector3::ZERO) * strength as f32;
            if crate::zz_own::says_again(&body, &["shove"]) {
                body.call(&k.shove, &[push.to_variant()]);
            } else {
                let before = body.get("push").to::<Vector3>();
                body.set("push", &(before + push).to_variant());
            }
            // `ZzZombieBody.Anim.STAGGER`.
            write(&mut body, &k.anim, 4_i64);
        });
    }

    /// `_enter_leap`: aims at where the target stands and throws the body there.
    #[func]
    fn enter_leap(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimZzPackBrain.enter_leap");
        PACK.with(|k| {
            let Some(npc) = KEYS.with(|zk| held::<Object>(&brain, &zk.npc)) else {
                return;
            };
            let Some(mut body) = held::<Node3D>(&npc, &k.node) else {
                return;
            };
            let mut b = brain.clone();
            let cfg: VarDictionary = read(&brain, &k.cfg);
            let pounce: VarDictionary = cfg
                .get("pounce")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default();
            if let Ok(mut struck) = brain.get(&k.hit_victims).try_to::<VarDictionary>() {
                struck.clear();
            }
            write(&mut b, &k.landed, false);
            let here = npc::position(&npc);
            let to = think::target_position(&b, here);
            write(&mut b, &k.locked_target, to);
            let flat = Vector3::new(to.x - here.x, 0.0, to.z - here.z);
            let length = f64::from(flat.length());
            let dir = if length > 0.01 {
                flat.normalized()
            } else {
                -body.get_global_transform().basis.col_c()
            };
            write(&mut b, &k.locked_dir, dir);
            let time = (length / number(&pounce, "speed", 17.0).max(1.0)).max(0.25);
            let up = ((f64::from(to.y - here.y) + 10.0 * time * time) / time).clamp(3.0, 14.0);
            static POSE: crate::stock::Stock =
                crate::stock::Stock::new("zhm_brain.gd", &["_set_action"]);
            if POSE.extends(&b)
                && POSE.own(&b) == 0
                && let Some(mut adapter) = held::<Object>(&b, &k.pack_body)
            {
                write(&mut adapter, &k.action, LEAP_POSE);
            } else {
                b.call(&k.set_action, &[LEAP_POSE.to_variant()]);
            }
            let velocity = dir * (length / time) as f32 + Vector3::new(0.0, up as f32, 0.0);
            super::brains_common::launch(&mut body.upcast::<Object>(), velocity);
        });
    }
}

/// What a hit leaves in a pack special's own mind; nothing for any other brain.
pub(crate) fn hurt(brain: &Gd<Object>, amount: f64, by: &StringName) {
    super::mutants::hurt(brain, amount, by);
}

pub(crate) fn stagger_stock(
    brain: &mut Gd<Object>,
    direction: Vector3,
    seconds: f64,
    strength: f64,
) -> bool {
    static PACKED: crate::stock::Stock =
        crate::stock::Stock::new("zz_pack_brains.gd", &["stagger"]);
    static COMMON: crate::stock::Stock = crate::stock::Stock::new(
        "zz_common_brain.gd",
        &[
            "stagger",
            "_on_staggered",
            "cancel_swing",
            "pace_every",
            "now",
        ],
    );
    if PACKED.extends(brain)
        && PACKED.own(brain) == 0
        && let Ok(native) = brain.get("_pack_mind").try_to::<Gd<GSSimZzPackBrain>>()
    {
        native
            .bind()
            .stagger(brain.clone(), direction, seconds, strength);
        return true;
    }
    if !COMMON.extends(brain) || COMMON.own(brain) != 0 {
        return false;
    }
    let clock = crate::game_frame::obj(brain, "context")
        .map_or(0., |c| crate::game_frame::num(&c, "now"))
        .max(crate::game_frame::num(brain, "_driven_clock"));
    let until = crate::game_frame::num(brain, "stagger_until").max(clock + seconds);
    brain.set("stagger_until", &until.to_variant());
    brain.set("_every", &1i64.to_variant());
    #[cfg(all(feature = "npc_ai_think", feature = "senses"))]
    crate::gs_npc::events::pace_every(brain, 1);
    brain.set("_swing_at", &f64::INFINITY.to_variant());
    if let Some(mut body) =
        crate::game_frame::obj(brain, "npc").and_then(|npc| crate::game_frame::obj(&npc, "node"))
    {
        let push = Vector3::new(direction.x, 0., direction.z)
            .try_normalized()
            .unwrap_or_default()
            * strength as f32;
        if crate::zz_own::says_again(&body, &["shove"]) {
            body.call("shove", vslice![push]);
        } else {
            let before = body.get("push").to::<Vector3>();
            body.set("push", &(before + push).to_variant());
        }
        body.set("anim", &4i64.to_variant());
    }
    true
}
