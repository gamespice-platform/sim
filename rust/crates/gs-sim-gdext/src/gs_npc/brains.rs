//! One brain's turn, as `GSNpcBrain.think` takes it: the stock AI thinks here, and the script is called only for a brain
//! that overrides the hook.

use godot::prelude::*;

use crate::gs_npc_ai::{steer_brain, think};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    active,
    age,
    brain,
    drive,
    gather = "_npc_gather",
    decide = "_npc_decide",
    apply = "_npc_apply",
    driven = "_npc_driven",
    pace_give = "_pace_give",
    pace_take = "_pace_take",
    paces,
    splits_think,
    think,
    think_paced,
    npc_think = "_npc_think",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const THINK: u32 = 1;
const SPLITS: u32 = 1 << 1;
const PACES: u32 = 1 << 2;
const PACED: u32 = 1 << 3;

static BASE: Stock = Stock::new(
    "gs_npc_brain.gd",
    &["think", "splits_think", "paces", "think_paced"],
);

/// The brain of an NPC, when it has one.
pub(crate) fn of(npc: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| held(npc, &k.brain))
}

/// Whether the brain wants its ticks counted for it: it paces and nobody drives it.
pub(crate) fn wants_pace(npc: &Gd<Object>) -> bool {
    let Some(brain) = of(npc) else { return false };
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains::is_zombie(&brain) && !crate::zz_own::says_again(&brain, &["paces"]) {
        return KEYS.with(|k| held::<Object>(&brain, &k.drive).is_none());
    }
    BASE.own(&brain) & PACES != 0
        && KEYS.with(|k| {
            brain.clone().call(&k.paces, &[]).booleanize()
                && held::<Object>(&brain, &k.drive).is_none()
        })
}

/// The brain's own counters: ticks since its last think, seconds owed, think every.
pub(crate) fn pace_take(brain: &Gd<Object>) -> (i64, f64, i64) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains::is_zombie(brain) && !crate::zz_own::says_again(brain, &["_pace_take"]) {
        return (
            brain.get("_since_thought").to(),
            brain.get("_owed_delta").to(),
            brain.get("_every").to(),
        );
    }
    let c: VarArray = KEYS
        .with(|k| brain.clone().call(&k.pace_take, &[]))
        .try_to()
        .unwrap_or_default();
    let num = |i: usize| c.get(i).and_then(|v| v.try_to_relaxed::<f64>().ok());
    (
        num(0).unwrap_or(0.0) as i64,
        num(1).unwrap_or(0.0),
        num(2).unwrap_or(1.0) as i64,
    )
}

/// The counters handed back, so the brain counts on from them.
pub(crate) fn pace_give(brain: &Gd<Object>, since: i64, owed: f64, every: i64) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains::is_zombie(brain) && !crate::zz_own::says_again(brain, &["_pace_give"]) {
        let mut brain = brain.clone();
        brain.set("_since_thought", &since.to_variant());
        brain.set("_owed_delta", &owed.to_variant());
        brain.set("_every", &every.to_variant());
        return;
    }
    KEYS.with(|k| {
        brain.clone().call(
            &k.pace_give,
            &[since.to_variant(), owed.to_variant(), every.to_variant()],
        )
    });
}

/// A paced think owing `owed` seconds; how many ticks until the next.
pub(crate) fn think_paced(brain: &Gd<Object>, owed: f64) -> i64 {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains::is_zombie(brain) {
        grow(brain, owed);
        return crate::zz::brains::think(brain, owed);
    }
    if BASE.own(brain) & PACED != 0 {
        return KEYS
            .with(|k| brain.clone().call(&k.think_paced, &[owed.to_variant()]))
            .try_to_relaxed()
            .unwrap_or(1);
    }
    grow(brain, owed);
    turn(brain, owed);
    1
}

/// One unpaced think. A brain that gathers, decides and applies hands back what it gathered, and is decided after everyone.
pub(crate) fn think(brain: &Gd<Object>, delta: f64) -> Option<Variant> {
    let own = BASE.own(brain);
    // The spawner asks a splitting brain for its gather alone, whatever its `think` does.
    if own & SPLITS != 0 && KEYS.with(|k| brain.clone().call(&k.splits_think, &[]).booleanize()) {
        grow(brain, delta);
        return Some(KEYS.with(|k| brain.clone().call(&k.gather, &[delta.to_variant()])));
    }
    if own & THINK != 0 {
        KEYS.with(|k| brain.clone().call(&k.think, &[delta.to_variant()]));
        return None;
    }
    grow(brain, delta);
    if !driven(brain, delta) {
        turn(brain, delta);
    }
    None
}

fn grow(brain: &Gd<Object>, by: f64) {
    KEYS.with(|k| write(&mut brain.clone(), &k.age, read::<f64>(brain, &k.age) + by));
}

/// Moves the brain from its drive, when somebody holds it.
fn driven(brain: &Gd<Object>, delta: f64) -> bool {
    KEYS.with(|k| {
        let active = held::<Object>(brain, &k.drive).is_some_and(|d| read::<bool>(&d, &k.active));
        if active {
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "crowd",
                feature = "brain",
                feature = "survivors",
                feature = "threat"
            ))]
            if crate::zz::brains::drive::run(brain, delta) {
                return true;
            }
            static DRIVE: Stock = Stock::new("gs_npc_brain.gd", &["_npc_driven"]);
            if DRIVE.extends(brain) && DRIVE.own(brain) == 0 {
                return true;
            }
            brain.clone().call(&k.driven, &[delta.to_variant()]);
        }
        active
    })
}

/// `_npc_think`: here for the stock AI, else the brain's own.
fn turn(brain: &Gd<Object>, delta: f64) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains::is_zombie(brain) {
        crate::zz::brains::turn(brain, delta);
        return;
    }
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::pack_brain::turn(brain, delta) {
        return;
    }
    if think::is_stock(brain) {
        think::run(brain, delta);
    } else if steer_brain::is_stock(brain) {
        steer_brain::run(brain, delta);
    } else {
        static DEFAULT: Stock = Stock::new("gs_npc_brain.gd", &["_npc_think"]);
        if DEFAULT.extends(brain) && DEFAULT.own(brain) == 0 {
            return;
        }
        KEYS.with(|k| brain.clone().call(&k.npc_think, &[delta.to_variant()]));
    }
}

/// `GSNpcBrain.think`, for a host that calls one brain itself.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcBrains {}

#[godot_api]
impl GSSimNpcBrains {
    /// One whole tick of `brain`, gather, decide and apply included.
    #[func]
    fn think(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcBrains.think");
        grow(&brain, delta);
        if driven(&brain, delta) {
            return;
        }
        let splits = BASE.own(&brain) & SPLITS != 0
            && KEYS.with(|k| brain.clone().call(&k.splits_think, &[]).booleanize());
        if !splits {
            turn(&brain, delta);
            return;
        }
        KEYS.with(|k| {
            let mut brain = brain;
            let data = brain.call(&k.gather, &[delta.to_variant()]);
            let intent = brain.call(&k.decide, &[data]);
            brain.call(&k.apply, &[intent]);
        });
    }
}
