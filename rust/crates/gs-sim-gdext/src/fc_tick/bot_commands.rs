//! Fatal Contact's think presses (fc_bot_commands.gd): the pending bots' intents pressed into commands by the bot table.
//! The script object keeps whether the throws are handed over, the rules and the counts.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::bots::GSSimFcBotTick;
use super::{as_object, float, int, object};
use crate::roster_bots::GSSimRosterBots;

fn usec() -> i64 {
    godot::classes::Time::singleton().get_ticks_usec() as i64
}

/// `script.name += by`, a static counter.
fn count(script: &mut Gd<Object>, name: &str, by: i64) {
    let had = int(&script.get(name));
    script.set(name, &(had + by).to_variant());
}

/// `script.name[at] += by`, a static packed array.
fn count_at(script: &mut Gd<Object>, name: &str, at: i64, by: i64) {
    let Ok(mut held) = script.get(name).try_to::<PackedInt64Array>() else {
        return;
    };
    if let Some(slot) = held.as_mut_slice().get_mut(at as usize) {
        *slot += by;
    }
    script.set(name, &held.to_variant());
}

impl GSSimFcBotTick {
    /// Closes the thinks of the `pending` bots into `out`, on `tiers`' beats or, when nil, on `think_every`; false,
    /// with nothing taken, when gs-sim declines. `clock` is the tick and the tick rate.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn act(
        &self,
        commands: &mut Gd<Object>,
        table: Variant,
        tiers: &Variant,
        players: &Variant,
        minds: &Variant,
        pending: &Variant,
        clock: (i64, f64),
        out: &Variant,
    ) -> bool {
        let Some(mut table) = as_object(&table) else {
            return false;
        };
        if !commands.get("synced").booleanize() {
            self.sync(commands, &mut table, players, minds);
        }
        let mut own = self.script("commands");
        let n = int(&pending.call("size", &[]));
        let done = self.press(commands, table, tiers, players, minds, pending, clock, out);
        count(
            &mut own,
            if done {
                "native_thinks"
            } else {
                "script_thinks"
            },
            n,
        );
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn press(
        &self,
        commands: &Gd<Object>,
        mut table: Gd<Object>,
        tiers: &Variant,
        players: &Variant,
        minds: &Variant,
        pending: &Variant,
        (tick, tick_rate): (i64, f64),
        out: &Variant,
    ) -> bool {
        let bots = self.script("bots");
        let mut bots_call = bots.clone();
        let shared = PackedInt64Array::from(
            &[
                int(&bots.get("think_floor")),
                int(&bots.get("think_floor_engaged")),
                int(&self.script("weapon_ids").call("thrown_slot", &[])),
            ][..],
        );
        let after = usec();
        let Some(mut roster) = object(commands, "roster") else {
            return false;
        };
        // Makes the native loops on first use and tells them the guns.
        let Some(native) = as_object(&roster.call("ready", &[])) else {
            return false;
        };
        let Ok(mut native) = native.try_cast::<GSSimRosterBots>() else {
            return false;
        };
        let (Ok(players), Ok(minds), Ok(pending)) = (
            players.try_to::<AnyArray>(),
            minds.try_to::<AnyArray>(),
            pending.try_to::<AnyArray>(),
        ) else {
            return false;
        };
        let world = pending
            .get(0)
            .and_then(|first| minds.get(int(&first) as usize))
            .and_then(|mind| as_object(&mind))
            .and_then(|mind| object(&mind, "t_world"));
        let surf = world
            .clone()
            .and_then(|mut world| as_object(&world.call("surf_at", &[tick.to_variant()])));
        match &surf {
            None => native.bind_mut().set_surf(None, false, false),
            Some(pilot) => {
                let id = pilot.instance_id();
                let known = native.bind().stock_of.filter(|(of, _)| *of == id);
                let stock = match known {
                    Some((_, stock)) => stock,
                    None => {
                        let stock = roster
                            .call("stock_surf", &[pilot.to_variant()])
                            .booleanize();
                        native.bind_mut().stock_of = Some((id, stock));
                        stock
                    }
                };
                let doors = !pilot.get("teleports").call("is_empty", &[]).booleanize();
                native
                    .bind_mut()
                    .set_surf(Some(pilot.clone()), doors, !stock);
            }
        }
        let mut cost = self.script("cost");
        let timed = surf.as_ref().filter(|_| cost.get("enabled").booleanize());
        let steered = timed.map_or(0, |pilot| int(&pilot.get("steer_usec")));
        native.bind_mut().push(
            minds.clone(),
            players.clone(),
            pending.clone(),
            Vector2i::new(tick as i32, int(&self.constant("gun_beat")) as i32),
            tick_rate,
            bots_call.call("coasting_on", &[]).booleanize(),
            bots.get("recoil_compensation").booleanize(),
            float(&bots.get("recoil_control")),
        );
        if let Some(pilot) = timed {
            cost.call(
                "add_usec",
                &[
                    StringName::from("surf_pilot").to_variant(),
                    (int(&pilot.get("steer_usec")) - steered).to_variant(),
                    "bots' rides".to_variant(),
                ],
            );
        }
        let aims = native.bind().tallies();
        let (aimed, scripted) = (i64::from(aims.x), i64::from(aims.y));
        let mut phases = self.script("phases");
        let at = int(&self.constant("phase_bots"));
        count_at(&mut phases, "native_calls", at, aimed);
        count_at(&mut phases, "script_calls", at, scripted);
        count(&mut roster, "taken", aimed + scripted);
        count(&mut roster, "refused", pending.len() as i64 - aimed - scripted);
        let mut probe = self.script("probe");
        probe.call(
            "add",
            &[
                StringName::from("bot_after").to_variant(),
                after.to_variant(),
            ],
        );
        let tail = if probe.get("fine").booleanize() {
            usec()
        } else {
            0
        };
        let acted = if phases.get("timing").booleanize() {
            usec()
        } else {
            0
        };
        let rows = native.bind().ints();
        let ints = native
            .bind()
            .press(rows, minds.clone(), players.clone(), pending.clone());
        let floats = native.bind().floats();
        let ats = native.bind().ats();
        let recoil = native.bind().recoil();
        let got = if tiers.is_nil() {
            // With the tiers off, who is near comes from the world's contact columns (none: every bot thinks every tick).
            let near = world
                .and_then(|mut world| as_object(&world.call("table", &[])))
                .or_else(|| as_object(&self.script("contacts").call("new", &[])));
            let Some(near) = near else {
                return false;
            };
            let ids = near.get("ids");
            let every = if ids.call("is_empty", &[]).booleanize() {
                1
            } else {
                int(&bots.get("_every"))
            };
            table.call(
                "act_flat",
                &[
                    tick.to_variant(),
                    tick_rate.to_variant(),
                    ints.to_variant(),
                    floats.to_variant(),
                    ats.to_variant(),
                    recoil.to_variant(),
                    every.to_variant(),
                    bots.get("think_near"),
                    shared.to_variant(),
                    ids,
                    near.get("positions"),
                    near.get("flags"),
                    near.get("teams"),
                ],
            )
        } else {
            table.call(
                "act",
                &[
                    tick.to_variant(),
                    tick_rate.to_variant(),
                    ints.to_variant(),
                    floats.to_variant(),
                    ats.to_variant(),
                    recoil.to_variant(),
                    tiers.clone(),
                    shared.to_variant(),
                ],
            )
        };
        if acted != 0 {
            count_at(
                &mut phases,
                "native_us",
                int(&self.constant("us_think")),
                usec() - acted,
            );
        }
        let got = got.try_to::<PackedFloat64Array>().unwrap_or_default();
        if !native.bind().take(got, minds, players, pending, out.clone()) {
            return false;
        }
        if tail != 0 {
            probe.call(
                "lap",
                &[StringName::from("ba_tail").to_variant(), tail.to_variant()],
            );
        }
        true
    }

    /// The rules of a command and every throw under way, from script into `table`.
    fn sync(
        &self,
        commands: &mut Gd<Object>,
        table: &mut Gd<Object>,
        players: &Variant,
        minds: &Variant,
    ) {
        let mut bots = self.script("bots");
        let Ok(mut rules) = commands.get("_rules").try_to::<PackedInt64Array>() else {
            return;
        };
        if let [.., moves, fires] = rules.as_mut_slice() {
            *moves = int(&bots.call("held_moves", &[]));
            *fires = int(&bots.call("held_fires", &[]));
        }
        table.call("set_sprint", &[self.constant("sprint")]);
        let synced = table
            .call(
                "set_rules",
                &[
                    rules.to_variant(),
                    self.constant("cook_sec"),
                    self.constant("give_up_sec"),
                ],
            )
            .booleanize();
        commands.set("synced", &synced.to_variant());
        for i in 0..int(&minds.call("size", &[])) {
            let at = [i.to_variant()];
            if players.call("get", &at).is_nil() {
                continue;
            }
            let Some(mind) = as_object(&minds.call("get", &at)) else {
                continue;
            };
            table.call(
                "import_throw",
                &[
                    i.to_variant(),
                    mind.get("throw_stage"),
                    mind.get("throw_view"),
                    mind.get("throw_back"),
                    mind.get("throw_at"),
                    mind.get("throw_cook_from"),
                ],
            );
        }
    }
}
