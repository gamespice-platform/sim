//! `GSNpcAiSteerBrain`: a brain for a crowd that needs steering and no tree. It seeks its target, or wanders, and keeps
//! its spacing.

use godot::prelude::*;

use super::{motion, npc, tactics, think};
use crate::names::{held, names, read, write};
use crate::npc_steer;
use crate::stock::Stock;

names!(Keys {
    def,
    meta,
    npc,
    seed,
    ticks = "_ticks",
    wander_angle = "_wander_angle",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const OWN_THINK: u32 = 0b1111;

static STOCK: Stock = Stock::new(
    "gs_npc_ai_steer_brain.gd",
    &[
        "_npc_think",
        "_npc_gather",
        "_npc_decide",
        "_npc_apply",
        "tune",
    ],
);
const TUNE: u32 = 1 << 4;

/// Whether `brain`, one that does not think as the stock AI, is a steer brain that thinks as the stock one does.
pub(crate) fn is_stock(brain: &Gd<Object>) -> bool {
    KEYS.with(|k| !brain.get(&k.wander_angle).is_nil()) && STOCK.own(brain) & OWN_THINK == 0
}

/// A number out of the definition's meta.
fn tune(k: &Keys, b: &Gd<Object>, npc: &Gd<Object>, key: &str, fallback: f64) -> f64 {
    if STOCK.own(b) & TUNE != 0 {
        return b
            .clone()
            .call(
                "tune",
                &[StringName::from(key).to_variant(), fallback.to_variant()],
            )
            .try_to_relaxed()
            .unwrap_or(fallback);
    }
    held::<Object>(npc, &k.def)
        .map(|d| read::<VarDictionary>(&d, &k.meta))
        .and_then(|m| m.get(key))
        .filter(|v| matches!(v.get_type(), VariantType::INT | VariantType::FLOAT))
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(fallback)
}

pub(crate) fn run(b: &Gd<Object>, delta: f64) {
    KEYS.with(|k| {
        let ticks: i64 = read(b, &k.ticks);
        write(&mut b.clone(), &k.ticks, ticks + 1);
        let Some(npc) = tactics::living(b) else {
            return;
        };

        let here = npc::position(&npc);
        let goal = if npc::has_target(&npc) {
            think::target_position(b, tactics::NOWHERE)
        } else {
            tactics::NOWHERE
        };
        let spacing = tune(k, b, &npc, "spacing", 1.6);
        let apart = motion::separation(b, here, spacing, motion::right_of(npc::facing(&npc)));
        let mut mixed = VarArray::new();
        mixed.push(&npc.get(&k.seed));
        mixed.push(&ticks.to_variant());
        let seed = i64::from(mixed.to_variant().hash_u32());
        let jitter = tune(k, b, &npc, "wander_jitter", 0.3);
        let (dir, angle) =
            npc_steer::wish(here, goal, apart, read(b, &k.wander_angle), jitter, seed);
        write(&mut b.clone(), &k.wander_angle, angle);
        if dir == Vector3::ZERO {
            return;
        }
        let speed = tune(k, b, &npc, "speed", 4.0);
        motion::steer_toward(b, here + dir * 4.0, speed, delta);
    });
}

/// `GSNpcAiSteerBrain._npc_think`, for a brain that calls it itself.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiSteerBrain {}

#[godot_api]
impl GSSimNpcAiSteerBrain {
    #[func]
    fn run(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcAiSteerBrain.run");
        run(&brain, delta);
    }
}

/// [`tune`] for a caller outside this file: the brain's own figure for `key`, or `fallback`.
pub(crate) fn tuned(b: &Gd<Object>, npc: &Gd<Object>, key: &str, fallback: f64) -> f64 {
    KEYS.with(|k| tune(k, b, npc, key, fallback))
}
