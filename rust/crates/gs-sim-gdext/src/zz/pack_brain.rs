//! `GSSimZzPackBrain`: what game-zombie-zone's generated pack brain (`zz_pack_brains.gd`) does around the pack's own
//! think and leap: stagger, the forced target, the lure, the gait and barricade bashing. A pack brain that declares
//! `_ticklure` or `_bash_if_barred` itself is still asked.

use godot::prelude::*;

use super::brains::{KEYS, Z, anim};
use crate::any_dict;
use crate::gs_npc_ai::{motion, npc};
use crate::names::{held, names, read, write};

names!(PackKeys {
    add_bleed = "_add_bleed",
    action,
    bash_if_barred = "_bash_if_barred",
    body = "_body",
    cfg,
    context,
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
    locked_dir = "_locked_dir",
    lure,
    machine,
    node,
    now,
    pack_body = "_pack_body",
    pounce,
    scale = "_scale",
    speed_scale,
    stagger_until = "_stagger_until",
    survivor_alive,
    targets_within = "_targets_within",
    tick_bleeds = "_tick_bleeds",
    ticklure = "_ticklure",
    wish,
});

thread_local! {
    static PACK: PackKeys = PackKeys::default();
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
    d.get(key).and_then(|v| v.try_to_relaxed().ok()).unwrap_or(fallback)
}

fn now(k: &PackKeys, brain: &Gd<Object>) -> Option<f64> {
    held::<Object>(brain, &k.context).map(|context| read(&context, &k.now))
}

/// Told of a lure, and no survivor to hunt.
fn luring(k: &PackKeys, brain: &Gd<Object>, npc: Option<&Gd<Object>>) -> bool {
    let lure: Vector3 = brain.get(&k.lure).try_to().unwrap_or(Vector3::INF);
    let forced: StringName = read(brain, &k.forced);
    lure != Vector3::INF
        && forced.is_empty()
        && npc.is_some_and(|npc| !npc.clone().call(&k.has_target, &[]).booleanize())
}

/// The survivor it was told to hunt stays its target while they live; once they are gone it forgets.
fn keep_forced(k: &PackKeys, z: &Z) {
    let forced: StringName = read(&z.b, &k.forced);
    if forced.is_empty() {
        return;
    }
    if !z.ask(&k.survivor_alive, &[forced.to_variant()]).booleanize() {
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
    let scale = if brain.has_method(&k.scale) {
        brain
            .clone()
            .call(&k.scale, &[k.speed_scale.to_variant()])
            .try_to_relaxed()
            .unwrap_or(1.0)
    } else {
        1.0
    };
    motion::steer_along_path(brain, lure, number(&cfg, "walk_speed", 3.0) * scale, delta);
}

/// With no pose asked for, the gait the body is moving at.
fn apply_gait(k: &PackKeys, z: &Z) {
    let brain = &z.b;
    let adapter = held::<Object>(brain, &k.pack_body)
        .or_else(|| brain.clone().call(&k.body, &[]).try_to::<Option<Gd<Object>>>().ok().flatten());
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

/// Pressed against a barricade it was walking into on the hunt (or to a lure): stops, faces it and tears at it.
fn bash_if_barred(k: &PackKeys, z: &Z, delta: f64) {
    let brain = &z.b;
    if brain.has_method(&k.bash_if_barred) {
        brain.clone().call(&k.bash_if_barred, &[delta.to_variant()]);
        return;
    }
    let hunting = held::<Object>(brain, &k.machine).is_some_and(|mut machine| {
        let state: StringName = machine
            .call(&k.current, &[])
            .try_to()
            .unwrap_or_default();
        state == StringName::from("hunt") || state == StringName::from("idle")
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
        PACK.with(|k| {
            KEYS.with(|zk| {
                let Some(z) = Z::of(zk, &brain) else {
                    return STOP;
                };
                if now(k, &brain).is_some_and(|now| now < read::<f64>(&brain, &k.stagger_until)) {
                    motion::halt(&brain);
                    return STOP;
                }
                keep_forced(k, &z);
                let npc = held::<Object>(&brain, &zk.npc);
                if !luring(k, &brain, npc.as_ref()) {
                    return THINK;
                }
                follow_lure(k, &z, delta);
                FINISH
            })
        })
    }

    /// After the think: the gait, then a barricade in the way.
    #[func]
    fn finish(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzPackBrain.finish");
        PACK.with(|k| {
            KEYS.with(|zk| {
                let Some(z) = Z::of(zk, &brain) else {
                    return;
                };
                apply_gait(k, &z);
                if npc::is_alive(&z.npc) {
                    bash_if_barred(k, &z, delta);
                }
            });
        });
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
                .and_then(|mut machine| machine.call(&k.current, &[]).try_to().ok())
                .unwrap_or_default();
            if state == StringName::from("hunt") {
                StringName::from("chase")
            } else {
                state
            }
        })
    }

    /// The game's pounce on the wrapped body: flies until it is down, hits who is near, lands.
    #[func]
    fn leap(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimZzPackBrain.leap");
        PACK.with(|k| {
            let Some(npc) = KEYS.with(|zk| held::<Object>(&brain, &zk.npc)) else {
                return;
            };
            let Some(body) = held::<Object>(&npc, &k.node) else {
                return;
            };
            let mut b = brain.clone();
            motion::face(&brain, read::<Vector3>(&brain, &k.locked_dir));
            b.call(&k.tick_bleeds, &[]);
            let (Some(context), Some(mut machine)) = (
                held::<Object>(&brain, &k.context),
                held::<Object>(&brain, &k.machine),
            ) else {
                return;
            };
            let at: f64 = read(&context, &k.now);
            let elapsed: f64 = machine
                .call(&k.elapsed, &[at.to_variant()])
                .try_to_relaxed()
                .unwrap_or_default();
            let flying = KEYS.with(|zk| read::<bool>(&body, &zk.flying));
            if elapsed < 0.12 || flying {
                return;
            }
            if !read::<bool>(&brain, &k.landed) {
                write(&mut b, &k.landed, true);
                let cfg: VarDictionary = read(&brain, &k.cfg);
                let pounce: VarDictionary = cfg
                    .get("pounce")
                    .and_then(|v| v.try_to().ok())
                    .unwrap_or_default();
                let radius = number(&pounce, "hit_radius", 1.8);
                let damage = number(&pounce, "damage", 24.0);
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
                        &[
                            id.clone(),
                            damage.to_variant(),
                            k.pounce.to_variant(),
                            push,
                        ],
                    );
                    b.call(&k.add_bleed, &[id]);
                }
            }
            machine.call(&k.go_to, &[context.to_variant(), k.land.to_variant()]);
        });
    }
}
