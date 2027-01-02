//! What a game's own controller does before and after its motor runs, for every walk that ticks one: Wipeout's course,
//! the toys of Hide n Seek and Murder Mystery that throw a person or carry them round, and Zombie Zone's movers.
//!
//! A controller whose class overrides the hook further is not answered here, so the walk calls its script.

use godot::builtin::{AnyDictionary, Callable};
use godot::classes::Node3D;
use godot::prelude::*;

use crate::game_frame::obj;
use crate::names::{held, names, read};
use crate::port_gs_props::toys;
use crate::stock::Stock;

type Obj = Gd<Object>;

const HOOKS: &[&str] = &["_on_pre_simulate", "_on_post_simulate", "is_thrown"];
const PRE: u32 = 1;
const POST: u32 = 2;
const THROWN: u32 = 4;
static HIDE_SEEK: Stock = Stock::new("hs_controller.gd", HOOKS);
static MURDER: Stock = Stock::new("mm_controller.gd", HOOKS);
/// Zombie Zone's controller only poses the map's movers first.
static ZOMBIE: Stock = Stock::new("zz_controller.gd", HOOKS);
/// The games those controllers ask, and the two answers a game of a developer's own may replace.
const ASKED: &[&str] = &["_launch", "_carry"];
const LAUNCH: u32 = 1;
const CARRY: u32 = 2;
static HIDE_SEEK_GAME: Stock = Stock::new("hs_game.gd", ASKED);
static MURDER_GAME: Stock = Stock::new("mm_game.gd", ASKED);

/// `GSFpsState.Mode.GROUND` and `AIR`.
const GROUND: i64 = 0;
const AIR: i64 = 1;
/// In the air for longer than any coyote time.
const LONG_GONE: f64 = 1000.0;

names!(Keys {
    before_fn,
    launcher,
    carrier,
    state,
    mode,
    position,
    velocity,
    ground_id,
    time_since_grounded,
    bounced,
    unthrown = "_unthrown_tick",
    replaying = "_replaying",
    body = "_body_node",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The hooks `controller`'s class overrides, or `None` when it is neither game's controller.
fn own(controller: &Obj) -> Option<u32> {
    [&HIDE_SEEK, &MURDER]
        .into_iter()
        .find(|stock| stock.extends(controller))
        .map(|stock| stock.own(controller))
}

/// Who answers for the toys underfoot.
enum Asked {
    /// The game's map has no toy box, or nobody is asked.
    Nobody,
    Toys(Obj),
    Own(Callable),
}

fn asked(controller: &Obj, key: &StringName, hook: usize, bit: u32) -> Asked {
    let Ok(ask) = controller.get(key).try_to::<Callable>() else {
        return Asked::Nobody;
    };
    if !ask.is_valid() {
        return Asked::Nobody;
    }
    if ask.method_name() != Some(StringName::from(ASKED[hook]))
        || ask.get_bound_arguments_count() != 0
    {
        return Asked::Own(ask);
    }
    let Some(game) = ask.object() else {
        return Asked::Own(ask);
    };
    let stock = [&HIDE_SEEK_GAME, &MURDER_GAME]
        .into_iter()
        .any(|stock| stock.extends(&game) && stock.own(&game) & bit == 0);
    if !stock {
        return Asked::Own(ask);
    }
    obj(&game, "map")
        .and_then(|map| obj(&map, "toys"))
        .map_or(Asked::Nobody, Asked::Toys)
}

/// The velocity a toy under the feet throws them at, and which toy.
fn launch(controller: &Obj, state: &Obj, k: &Keys) -> Option<(Vector3, i64)> {
    if crate::fps_state::read::<i64>(state, "mode") != GROUND {
        return None;
    }
    match asked(controller, &k.launcher, 0, LAUNCH) {
        Asked::Nobody => None,
        Asked::Toys(mut toys) => toys::launch_for(
            &mut toys,
            crate::fps_state::read(state, "position"),
            crate::fps_state::read(state, "velocity"),
        ),
        Asked::Own(ask) => {
            let out = ask
                .call(&[
                    crate::fps_state::get(state, "position"),
                    crate::fps_state::get(state, "velocity"),
                ])
                .try_to::<AnyDictionary>()
                .ok()?;
            Some((
                out.get("velocity")?.try_to().ok()?,
                out.get("index")?.try_to().ok()?,
            ))
        }
    }
}

fn stock_thrown(controller: &mut Obj, tick: i64) -> bool {
    KEYS.with(|k| {
        let Some(state) = held::<Object>(controller, &k.state) else {
            return false;
        };
        if crate::fps_state::read::<i64>(&state, "mode") != GROUND {
            return false;
        }
        if launch(controller, &state, k).is_some() {
            return true;
        }
        controller.set(&k.unthrown, &tick.to_variant());
        false
    })
}

fn stock_before(controller: &mut Obj, tick: i64) {
    let index = KEYS.with(|k| {
        if read::<i64>(controller, &k.unthrown) == tick {
            controller.set(&k.unthrown, &(-1i64).to_variant());
            return None;
        }
        let mut state = held::<Object>(controller, &k.state)?;
        let (velocity, index) = launch(controller, &state, k)?;
        state.set(&k.velocity, &velocity.to_variant());
        // In the air at once, as a jump leaves the ground, or the motor snaps them back.
        state.set(&k.mode, &AIR.to_variant());
        state.set(&k.time_since_grounded, &LONG_GONE.to_variant());
        (!read::<bool>(controller, &k.replaying)).then_some(index)
    });
    if let Some(index) = index {
        let bounced = KEYS.with(|k| k.bounced.clone());
        controller.emit_signal(&bounced, &[index.to_variant()]);
    }
}

fn stock_after(controller: &Obj, delta: f64) {
    KEYS.with(|k| {
        let Some(mut state) = held::<Object>(controller, &k.state) else {
            return;
        };
        if crate::fps_state::read::<i64>(&state, "mode") != GROUND {
            return;
        }
        let at: Vector3 = crate::fps_state::read(&state, "position");
        let carried = match asked(controller, &k.carrier, 1, CARRY) {
            Asked::Nobody => return,
            Asked::Toys(mut toys) => {
                let ground = crate::fps_state::read(&state, "ground_id");
                toys::carry_for(&mut toys, at, delta, ground).get("offset")
            }
            Asked::Own(ask) => ask
                .call(&[at.to_variant(), delta.to_variant(), state.get(&k.ground_id)])
                .try_to::<AnyDictionary>()
                .ok()
                .and_then(|out| out.get("offset")),
        };
        let offset: Vector3 = carried.and_then(|v| v.try_to().ok()).unwrap_or_default();
        if offset == Vector3::ZERO {
            return;
        }
        // The state as well as the body: the next move starts from it.
        state.set(&k.position, &(at + offset).to_variant());
        if let Some(mut body) = held::<Node3D>(controller, &k.body) {
            body.set_global_position(at + offset);
        }
    });
}

/// Zombie Zone's `_on_pre_simulate`: the map poses its movers. False when `before_fn` is not gs-sim's own, so the script
/// calls whatever a game of a developer's own put there.
fn pose_movers(controller: &Obj, tick: i64) -> bool {
    let before = KEYS.with(|k| controller.get(&k.before_fn));
    let Ok(before) = before.try_to::<Callable>() else {
        return true;
    };
    if !before.is_valid() {
        return true;
    }
    let native = before.get_bound_arguments().is_empty()
        && before
            .method_name()
            .is_some_and(|name| name == StringName::from("before"));
    let walk = before
        .object()
        .and_then(|of| of.try_cast::<crate::zz_after::GSSimZzAfterMove>().ok());
    match walk {
        Some(mut walk) if native => {
            walk.bind_mut().before(tick);
            true
        }
        _ => false,
    }
}

/// Before the motor. False when the controller's script has to be called.
pub(crate) fn before(controller: &Obj, tick: i64) -> bool {
    #[cfg(all(feature = "course", feature = "hazards"))]
    if crate::wipeout::walk::before(controller, tick) {
        return true;
    }
    if ZOMBIE.extends(controller) {
        return ZOMBIE.own(controller) & PRE == 0 && pose_movers(controller, tick);
    }
    if own(controller).is_none_or(|bits| bits & PRE != 0) {
        return false;
    }
    stock_before(&mut controller.clone(), tick);
    true
}

/// After the motor. False when the controller's script has to be called.
pub(crate) fn after(controller: &mut Obj, tick: i64, delta: f64) -> bool {
    #[cfg(all(feature = "course", feature = "hazards"))]
    if crate::wipeout::walk::after(controller, tick) {
        return true;
    }
    #[cfg(not(all(feature = "course", feature = "hazards")))]
    let _ = tick;
    if own(controller).is_none_or(|bits| bits & POST != 0) {
        return false;
    }
    stock_after(controller, delta);
    true
}

/// Whether a toy throws this person on `tick`, asked before it; the state must not change in between. When none does the
/// controller is told not to look again.
#[cfg_attr(not(feature = "brain"), allow(dead_code))]
pub(crate) fn thrown(controller: &mut Obj, tick: i64) -> bool {
    match own(controller) {
        Some(bits) if bits & THROWN == 0 => stock_thrown(controller, tick),
        _ => controller
            .call("is_thrown", &[tick.to_variant()])
            .booleanize(),
    }
}

/// The controllers' three hooks, for a tick the script steps itself and for an override that calls its parent.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyWalk {}

#[godot_api]
impl GSSimToyWalk {
    #[func]
    fn is_thrown(mut controller: Obj, tick: i64) -> bool {
        crate::calls::hit("GSSimToyWalk.is_thrown");
        stock_thrown(&mut controller, tick)
    }

    #[func]
    fn before(mut controller: Obj, tick: i64) {
        crate::calls::hit("GSSimToyWalk.before");
        stock_before(&mut controller, tick);
    }

    #[func]
    fn after(controller: Obj, delta: f64) {
        crate::calls::hit("GSSimToyWalk.after");
        stock_after(&controller, delta);
    }
}
