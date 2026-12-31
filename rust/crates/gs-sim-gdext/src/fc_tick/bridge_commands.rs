//! The commands of one server tick: the bots' thinks, their spacing and every peer's input, in the table the game ticks on.

use std::cell::{Cell, RefCell};

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::bot_commands::{count, count_at};
use super::bot_world::made;
use super::late::GSSimFcLate;
use super::probe::Probe;
use super::{as_object, float, int, object};

/// FcBotThreads.SB_GATHER and SB_APPLY.
const GATHER: i64 = 0;
const APPLY: i64 = 4;

#[derive(Default)]
pub(super) struct Commands {
    late: RefCell<Option<Gd<GSSimFcLate>>>,
    /// Whether gs-sim's player table takes told commands, asked once.
    tells: Cell<Option<bool>>,
}

/// The bots driven this tick, in one order: their nets, players and minds.
struct Driven {
    nets: AnyArray,
    players: AnyArray,
    minds: AnyArray,
}

impl Commands {
    /// Everybody's command by player id; the weapon commands are told to the resident player table on the way.
    pub(super) fn make(
        &self,
        bridge: &mut Gd<Object>,
        game: &mut Gd<Object>,
        probe: &mut Probe,
        tick: i64,
    ) -> Variant {
        let to = self.begin(bridge, game);
        let table = bridge.get("_command_table");
        table.call("clear", &[]);
        let lap = probe.lap_start();
        self.bots(bridge, game, tick);
        let lap = probe.lap("bc_bots", lap);
        let mut told = PackedInt64Array::new();
        if let Some(mut native) = object(bridge, "_roster_bots").and_then(|mut r| made(&mut r)) {
            #[cfg(feature = "coast")]
            if let Ok(roster) = native
                .clone()
                .try_cast::<crate::roster_bots::GSSimRosterBots>()
            {
                told = roster.bind().table(
                    bridge.get("_behaviours").to(),
                    table.to(),
                    bridge.get("_bot_minds").to(),
                    to.is_some(),
                );
            } else {
                told = read_table(&mut native, bridge, &table, to.is_some());
            }
            #[cfg(not(feature = "coast"))]
            {
                told = read_table(&mut native, bridge, &table, to.is_some());
            }
        }
        probe.lap("bc_table", lap);
        if let (Some(mut to), Some(mut walk)) = (to, object(bridge, "FcWalkTold"))
            && (told.is_empty() || tell(&mut to, told))
        {
            walk.set("live", &to.to_variant());
        }
        table
    }

    /// The tick is over; what it was told says nothing about the next.
    pub(super) fn close(&self, bridge: &Gd<Object>) {
        if let Some(mut walk) = object(bridge, "FcWalkTold") {
            walk.set("live", &Variant::nil());
            walk.set("to", &Variant::nil());
        }
    }

    /// The resident player table, ready to be told this tick's commands.
    fn begin(&self, bridge: &Gd<Object>, game: &Gd<Object>) -> Option<Gd<Object>> {
        let mut walk = object(bridge, "FcWalkTold")?;
        walk.set("live", &Variant::nil());
        if self.tells.get().is_none() {
            let available = godot::classes::ClassDb::singleton()
                .class_has_method("GSSimBotTable", "tell_to")
                && godot::classes::ClassDb::singleton()
                    .class_has_method("GSSimPlayerState", "moved_told");
            self.tells.set(Some(available));
            walk.set("_ok", &i64::from(available).to_variant());
        }
        let resident =
            object(&walk, "FcPlayerRow").is_some_and(|row| row.get("resident").booleanize());
        let mut to = object(game, "_native_tick")
            .and_then(|native| object(&native, "state"))
            .filter(|_| resident && self.tells.get() == Some(true));
        walk.set("to", &to.to_variant());
        if let Some(to) = &mut to {
            #[cfg(all(
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "volumes"
            ))]
            if let Ok(mut state) = to
                .clone()
                .try_cast::<crate::player_state::GSSimPlayerState>()
            {
                state.bind_mut().begin_told();
                return Some(to.clone());
            }
            to.call("begin_told", &[]);
        }
        to
    }

    /// Each driven bot's think, spacing and command. A bot sees the present, so its command has no view lag.
    fn bots(&self, bridge: &mut Gd<Object>, game: &mut Gd<Object>, tick: i64) {
        let Some(mut threads) = object(bridge, "FcBotThreads") else {
            return;
        };
        let timed = threads.get("phase_timers").booleanize();
        let mut since = Probe::now();
        let Some(driven) = gather(bridge, tick) else {
            return;
        };
        if timed {
            count_at(&mut threads, "phase_us", GATHER, Probe::now() - since);
            since = Probe::now();
        }
        let rate = int(&game.get("tick_rate"));
        if tick % (rate >> 1).max(1) == 0 {
            crate::fc_server::chores::rest(&driven.players, &driven.minds);
        }
        if !driven.nets.is_empty() {
            let mut late = self
                .late
                .borrow_mut()
                .get_or_insert_with(GSSimFcLate::new_gd)
                .clone();
            let mut out: Array<VarArray> = Array::new();
            for _ in 0..driven.nets.len() {
                out.push(&VarArray::new());
            }
            let native = late.bind_mut().bot_tick_native(threads.clone());
            if let Some(mut native) = as_object(&native) {
                let args = [
                    game.to_variant(),
                    driven.players.to_variant(),
                    driven.minds.to_variant(),
                    tick.to_variant(),
                    (rate as f64).to_variant(),
                    out.to_variant(),
                ];
                if let Ok(tick_native) = native.clone().try_cast::<super::bots::GSSimFcBotTick>() {
                    tick_native.bind().think_all(
                        game.clone(),
                        driven.players.to_variant(),
                        driven.minds.to_variant(),
                        tick,
                        rate as f64,
                        out.to_variant(),
                    );
                } else {
                    native.call("think_all", &args);
                }
            }
            since = Probe::now();
            write(bridge, game, &mut late, &driven, &out.to_variant());
        }
        if timed {
            count_at(&mut threads, "phase_us", APPLY, Probe::now() - since);
        }
    }
}

/// The bots whose net has a player. Scripted bots take the place of thinking: whoever listens to `bots_due` drives them.
fn gather(bridge: &mut Gd<Object>, tick: i64) -> Option<Driven> {
    let lists = ["_driven", "_driven_players", "_driven_minds"].map(|name| bridge.get(name));
    let clear = || {
        for list in &lists {
            list.call("clear", &[]);
        }
    };
    clear();
    if let Some(mut native) = object(bridge, "_roster_bots").and_then(|mut r| made(&mut r)) {
        let args = [
            bridge.get("_bot_minds"),
            bridge.get("_behaviours"),
            lists[0].clone(),
            lists[1].clone(),
            lists[2].clone(),
        ];
        #[cfg(feature = "coast")]
        if let Ok(roster) = native
            .clone()
            .try_cast::<crate::roster_bots::GSSimRosterBots>()
        {
            roster.bind().gather(
                args[0].to(),
                args[1].to(),
                args[2].clone(),
                args[3].clone(),
                args[4].clone(),
            );
        } else {
            native.call("gather", &args);
        }
        #[cfg(not(feature = "coast"))]
        native.call("gather", &args);
    }
    if bridge.get("bots_scripted").booleanize() {
        clear();
        bridge.emit_signal("bots_due", &[tick.to_variant()]);
    }
    let [nets, players, minds] = lists.map(|list| list.try_to::<AnyArray>().ok());
    Some(Driven {
        nets: nets?,
        players: players?,
        minds: minds?,
    })
}

/// Writes the thinks' pairs to the nets with the crowded bots turned: in one call, or the pairs first when the spacing has
/// hooks of its own.
fn write(
    bridge: &Gd<Object>,
    game: &Gd<Object>,
    late: &mut Gd<GSSimFcLate>,
    driven: &Driven,
    out: &Variant,
) {
    let Some(mut spacing) = object(bridge, "FcBotSpacing") else {
        return;
    };
    let native = late.bind_mut().spacing_native(spacing.clone());
    let mut native = as_object(&native);
    let (game, bots, nets) = (
        game.to_variant(),
        driven.players.to_variant(),
        driven.nets.to_variant(),
    );
    let turned = spacing.get("_turned");
    let radius = spacing.get("radius");
    let weight = object(&spacing, "spacing").map_or(0.0, |s| float(&s.get("weight")));
    let weight = weight.to_variant();
    let mut passed = false;
    if let Some(native) = &mut native {
        let args = [
            game.clone(),
            bots.clone(),
            bots.clone(),
            nets.clone(),
            out.clone(),
            turned.clone(),
            radius.clone(),
            weight.clone(),
        ];
        #[cfg(feature = "crowd")]
        if let Ok(mut stock) = native
            .clone()
            .try_cast::<crate::bot_spacing::GSSimBotSpacing>()
        {
            passed = stock.bind_mut().drive_made(
                game.to(),
                bots.to(),
                bots.to(),
                nets.to(),
                out.to(),
                turned.to(),
                radius.to(),
                weight.to(),
            ) >= 0;
        } else {
            passed = int(&native.call("drive_made", &args)) >= 0;
        }
        #[cfg(not(feature = "crowd"))]
        {
            passed = int(&native.call("drive_made", &args)) >= 0;
        }
    }
    if !passed {
        let Some(mut pairs) = object(bridge, "_roster_bots").and_then(|mut r| made(&mut r)) else {
            return;
        };
        #[cfg(feature = "coast")]
        if let Ok(roster) = pairs
            .clone()
            .try_cast::<crate::roster_bots::GSSimRosterBots>()
        {
            roster.bind().drive(nets.to(), out.to());
        } else {
            pairs.call("drive", vslice![nets, *out]);
        }
        #[cfg(not(feature = "coast"))]
        pairs.call("drive", vslice![nets, out]);
        let Some(native) = &mut native else {
            return;
        };
        let args = [game, bots.clone(), bots, nets, turned, radius, weight];
        #[cfg(feature = "crowd")]
        if let Ok(mut stock) = native
            .clone()
            .try_cast::<crate::bot_spacing::GSSimBotSpacing>()
        {
            passed = stock.bind_mut().drive(
                args[0].to(),
                args[1].to(),
                args[2].to(),
                args[3].to(),
                args[4].to(),
                args[5].to(),
                args[6].to(),
            ) >= 0;
        } else {
            passed = int(&native.call("drive", &args)) >= 0;
        }
        #[cfg(not(feature = "crowd"))]
        {
            passed = int(&native.call("drive", &args)) >= 0;
        }
    }
    if passed {
        count(&mut spacing, "native_passes", 1);
    }
}

fn read_table(
    native: &mut Gd<Object>,
    bridge: &Gd<Object>,
    table: &Variant,
    tell: bool,
) -> PackedInt64Array {
    native
        .call(
            "table",
            vslice![
                bridge.get("_behaviours"),
                *table,
                bridge.get("_bot_minds"),
                tell
            ],
        )
        .try_to()
        .unwrap_or_default()
}
fn tell(to: &mut Gd<Object>, told: PackedInt64Array) -> bool {
    #[cfg(all(
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "volumes"
    ))]
    if let Ok(mut state) = to
        .clone()
        .try_cast::<crate::player_state::GSSimPlayerState>()
    {
        return state.bind_mut().tell_commands(told);
    }
    to.call("tell_commands", vslice![told]).booleanize()
}
