//! `GSSimFcMoveSpeed`: how fast each player of Fatal Contact may run now, over `fc_effects.gd` (the server's effects) and
//! `GSSimFcObjectives` (a client, which has no effects layer).
//!
//! A speed is always made from the map's own (`fc_base_speed`, kept on the tunables): a live value scaled every tick would
//! compound to a standstill. Only players something changed for are looked at; everybody when tunables were written, a
//! flag changed hands or the roster did.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `GSObjectiveFlag.State.CARRIED`.
const CARRIED: i64 = 1;

static MANAGER: Stock = Stock::new("gs_effect_manager.gd", &["move_speed_scale"]);

names!(Keys {
    _players,
    objectives,
    ctf,
    rules,
    carrier_speed,
    flags,
    state,
    carrier,
    controller,
    tunables,
    max_speed,
    fc_base_speed,
    move_speed_scale,
    _states,
    _move_speed,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// What the last pass over everybody saw.
#[derive(Default, PartialEq)]
struct Seen {
    ids: Vec<i64>,
    carriers: Vec<i64>,
    carry: f64,
    writes: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcMoveSpeed {
    due: RefCell<BTreeSet<i64>>,
    seen: RefCell<Option<Seen>>,
    /// Whether the effect manager says when a scale moved ([method due]).
    told: Cell<bool>,
}

#[godot_api]
impl GSSimFcMoveSpeed {
    /// Whether [method due] is told of every scale that moves. Without it everybody is looked at every tick.
    #[func]
    pub(crate) fn set_told(&self, told: bool) {
        crate::calls::hit("GSSimFcMoveSpeed.set_told");
        self.told.set(told);
    }

    /// The scale of [param id] moved: `GSEffectManager.scales_changed`.
    #[func]
    fn due(&self, id: i64) {
        crate::calls::hit("GSSimFcMoveSpeed.due");
        self.due.borrow_mut().insert(id);
    }

    /// Writes the speeds that moved. [param manager] is the effect manager or null, [param ids] the game's players and
    /// [param writes] the count of tunables written elsewhere (`FcSideLoops.speed_writes`).
    #[func]
    pub(crate) fn apply(&self, game: Obj, manager: Option<Obj>, ids: AnyArray, writes: i64) {
        crate::calls::hit("GSSimFcMoveSpeed.apply");
        KEYS.with(|k| {
            let (carriers, carry) = carried(k, &game);
            let now = Seen {
                ids: ids
                    .iter_shared()
                    .filter_map(|id| id.try_to().ok())
                    .collect(),
                carriers,
                carry,
                writes,
            };
            // Taken before any script runs: a scale that moves meanwhile is due at the next tick.
            let due = std::mem::take(&mut *self.due.borrow_mut());
            let still = self.told.get() && self.seen.borrow().as_ref() == Some(&now);
            if still && due.is_empty() {
                return;
            }
            let Ok(players) = game.get(&k._players).try_to::<AnyDictionary>() else {
                return;
            };
            let scales = Scales::of(k, manager);
            let one = |id: i64| {
                let carry = if now.carriers.contains(&id) {
                    now.carry
                } else {
                    1.0
                };
                let player = players
                    .get(&id.to_variant())
                    .and_then(|p| p.try_to::<Obj>().ok());
                if let Some(player) = player {
                    set_speed(k, &player, || scales.scale(k, id) * carry);
                }
            };
            if still {
                due.into_iter().for_each(one);
            } else {
                now.ids.iter().copied().for_each(one);
                self.seen.replace(Some(now));
            }
        });
    }
}

/// Who carries a flag. Nobody outside capture the flag.
pub(crate) fn carriers(game: &Obj) -> Vec<i64> {
    KEYS.with(|k| carried(k, game).0)
}

/// Who carries a flag, and how fast a carrier may go. Nobody outside capture the flag.
fn carried(k: &Keys, game: &Obj) -> (Vec<i64>, f64) {
    let ctf = held::<Object>(game, &k.objectives).and_then(|o| held::<Object>(&o, &k.ctf));
    let Some(mut ctf) = ctf else {
        return (Vec::new(), 1.0);
    };
    let carry = held::<Object>(&ctf, &k.rules).map_or(1.0, |r| read(&r, &k.carrier_speed));
    #[cfg(feature = "objective")]
    let flags = crate::gs_objective::drive::flags_of(&mut ctf);
    #[cfg(not(feature = "objective"))]
    let flags = ctf.call(&k.flags, &[]).try_to::<AnyArray>().ok();
    let carriers = flags.map_or_else(Vec::new, |flags| {
        flags
            .iter_shared()
            .filter_map(|f| f.try_to::<Obj>().ok())
            .filter(|f| read::<i64>(f, &k.state) == CARRIED)
            .map(|f| f.get(&k.carrier).stringify().to_int())
            .collect()
    });
    (carriers, carry)
}

/// Where a player's effect scale is read.
enum Scales {
    None,
    /// The manager's own states.
    Stock(AnyDictionary),
    /// A manager that answers `move_speed_scale` itself.
    Asked(Obj),
}

impl Scales {
    fn of(k: &Keys, manager: Option<Obj>) -> Self {
        let Some(manager) = manager else {
            return Self::None;
        };
        if MANAGER.own(&manager) != 0 {
            return Self::Asked(manager);
        }
        match manager.get(&k._states).try_to() {
            Ok(states) => Self::Stock(states),
            Err(_) => Self::Asked(manager),
        }
    }

    fn scale(&self, k: &Keys, id: i64) -> f64 {
        match self {
            Self::None => 1.0,
            Self::Stock(states) => states
                .get(&id.to_variant())
                .and_then(|s| s.try_to::<Obj>().ok())
                .map_or(1.0, |s| read(&s, &k._move_speed)),
            Self::Asked(manager) => manager
                .clone()
                .call(&k.move_speed_scale, &[id.to_variant()])
                .try_to_relaxed()
                .unwrap_or(1.0),
        }
    }
}

fn set_speed(k: &Keys, player: &Obj, scale: impl FnOnce() -> f64) {
    let tunables =
        held::<Object>(player, &k.controller).and_then(|c| held::<Object>(&c, &k.tunables));
    let Some(mut tunables) = tunables else {
        return;
    };
    let speed_now: f64 = read(&tunables, &k.max_speed);
    let base = if tunables.has_meta(&k.fc_base_speed) {
        tunables
            .get_meta(&k.fc_base_speed)
            .try_to_relaxed()
            .unwrap_or(speed_now)
    } else {
        tunables.set_meta(&k.fc_base_speed, &speed_now.to_variant());
        speed_now
    };
    // Written only when it moves: a write bumps the tunables' revision and drops the motor's cached settings.
    let speed = base * scale();
    if speed_now != speed {
        write(&mut tunables, &k.max_speed, speed);
    }
}
