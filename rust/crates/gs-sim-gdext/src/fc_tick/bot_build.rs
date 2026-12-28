//! The bots' contact build around `GSSimBotContacts` (fc_bot_contacts.gd): the players gathered, the weapons in hand
//! and the world's contact table, once a tick. What it keeps between ticks stays on the FcBotContacts object.

use godot::prelude::*;

use super::bot_commands::count;
use super::bots::{GSSimFcBotTick, at, longs, size};
use super::{as_object, int, object};

/// What `GSBotWorld.set_rows` takes after the version.
pub(super) type Rows = [Variant; 7];

impl GSSimFcBotTick {
    /// `world`'s contacts for `players`, with their row table; the columns for its senses. None, with the contacts and
    /// the players cleared, without the library or when it refuses the players.
    pub(super) fn build_contacts(
        &self,
        world: &mut Gd<Object>,
        mut of: Gd<Object>,
        players: &Variant,
        tick: i64,
        (eye, aim): (f64, f64),
        teams: bool,
    ) -> Option<Rows> {
        let contacts = world.get("_contacts");
        let by_player = world.get("_players");
        let nobody = || {
            contacts.call("clear", &[]);
            by_player.call("clear", &[]);
        };
        let Some(mut sim) = object(&of, "_sim").or_else(|| as_object(&of.call("sim", &[]))) else {
            nobody();
            return None;
        };
        let id = world.instance_id().to_i64();
        if id != int(&of.get("_g_world")) || *players != of.get("_g_players") {
            self.gather_players(world, &mut of, players);
        }
        contacts.call("assign", &[of.get("_g_contacts")]);
        by_player.call("assign", &[of.get("_g_by_player")]);
        let list = of.get("_g_list");
        let fresh = of.get("_arms_fresh");
        let launch = object(world, "_tunables")
            .or_else(|| {
                let made = world.call("_body_tunables", &[]);
                world.set("_tunables", &made);
                as_object(&made)
            })
            .is_some_and(|tunables| tunables.get("launch_enabled").booleanize());
        let lap = self.lap_start();
        let wrote = int(&sim.call(
            "gather",
            &[
                list.clone(),
                contacts.clone(),
                teams.to_variant(),
                eye.to_variant(),
                aim.to_variant(),
                launch.to_variant(),
                true.to_variant(),
                fresh.clone(),
            ],
        ));
        let lap = self.lap("bcg_gather", lap);
        if wrote < 0 {
            self.error("bot contacts: gs-sim's gather refused these players");
            of.set("_arms_fresh", &false.to_variant());
            of.set("_g_world", &0_i64.to_variant());
            nobody();
            return None;
        }
        let n = size(&contacts);
        let mut script = self.script("contacts");
        count(&mut script, "built", 1);
        count(&mut script, "resident_ticks", 1);
        count(&mut script, "resident_wrote", wrote);
        count(&mut script, "resident_kept", n - wrote);
        let lap = self.lap("bcg_filled", lap);
        let moved = size(&sim.call("gather_arm_rows", &[]));
        count(&mut script, "arm_rows_kept", n - moved);
        // The world is asked only to rate or class a weapon it has not seen.
        let armed = sim.call(
            "arm",
            &[
                list,
                contacts.clone(),
                self.constant("weapon_def"),
                world.get("_rater"),
                Callable::from_object_method(world, "_class_of").to_variant(),
                fresh,
            ],
        );
        if armed.booleanize() {
            count(&mut script, "armed", 1);
        } else {
            self.error("bot contacts: gs-sim's arm declined these weapons");
        }
        of.set("_arms_fresh", &armed.booleanize().to_variant());
        let lap = self.lap("bcg_arm", lap);
        let ids = of.get("_g_ids");
        let Some(mut table) = object(&of, "_table").or_else(|| {
            let made = self.script("contact_table").call("new", &[]);
            of.set("_table", &made);
            as_object(&made)
        }) else {
            nobody();
            return None;
        };
        table.call(
            "take",
            &[
                tick.to_variant(),
                contacts.clone(),
                ids.clone(),
                sim.call("positions", &[]),
                sim.call("velocities", &[]),
                sim.call("floats", &[]),
                sim.call("teams", &[]),
                sim.call("flags", &[]),
                sim.call("points", &[]),
                sim.call("eyes", &[]),
                sim.call("alive", &[]),
            ],
        );
        world.call("set_table", &[table.to_variant()]);
        of.set("_tabled_tick", &tick.to_variant());
        of.set("_tabled_ids", &ids);
        count(&mut script, "tabled", 1);
        let lap = self.lap("bcg_table", lap);
        let rows = [
            contacts.call("duplicate", &[]),
            ids,
            table.get("points"),
            table.get("teams"),
            table.get("alive"),
            table.get("eyes"),
            table.get("positions"),
        ];
        self.lap("bcg_rows", lap);
        Some(rows)
    }

    /// The players as the gather takes them, each with its contact (last tick's object, or a new one), after the
    /// roster changed.
    fn gather_players(&self, world: &Gd<Object>, of: &mut Gd<Object>, players: &Variant) {
        let by_id = world.get("_by_id");
        of.set("_g_world", &world.instance_id().to_i64().to_variant());
        for list in ["_g_players", "_g_list"] {
            of.get(list).call("assign", std::slice::from_ref(players));
        }
        let (contacts, by_player) = (of.get("_g_contacts"), of.get("_g_by_player"));
        contacts.call("clear", &[]);
        by_player.call("clear", &[]);
        let mut ids = PackedInt64Array::new();
        for i in 0..size(players) {
            let player = at(players, i);
            let Some(id) = as_object(&player).map(|p| p.get("player_id")) else {
                continue;
            };
            let mut contact = by_id.call("get", std::slice::from_ref(&id));
            if contact.is_nil() {
                contact = self.script("contact").call("new", &[]);
                if let Some(mut made) = as_object(&contact) {
                    made.set("id", &id);
                }
                by_id.call("set", &[id.clone(), contact.clone()]);
            }
            contacts.call("append", &[contact]);
            by_player.call("set", &[id.clone(), player]);
            ids.push(int(&id));
        }
        // A new array each time: the world's table rebuilds its id index only when it is handed another one.
        of.set("_g_ids", &ids.to_variant());
    }

    /// The live people's eyes and views and the live bots' ids and positions, from the table filled at `tick`.
    pub(super) fn tier_rows(
        &self,
        of: &Gd<Object>,
        brains: &Variant,
        tick: i64,
    ) -> Option<[Variant; 4]> {
        let mut sim = object(of, "_sim")?;
        if tick != int(&of.get("_tabled_tick")) {
            return None;
        }
        let got = sim.call(
            "world_rows",
            &[
                of.get("_tabled_ids"),
                longs(brains).to_variant(),
                true.to_variant(),
                0.0_f64.to_variant(),
            ],
        );
        if size(&got) != 7 {
            self.error("bot contacts: gs-sim's world_rows does not fit this table");
            return None;
        }
        Some([at(&got, 0), at(&got, 1), at(&got, 2), at(&got, 3)])
    }
}
