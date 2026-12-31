//! The bots' contact build around `GSSimBotContacts` (fc_bot_contacts.gd): the players gathered, the weapons in hand
//! and the world's contact table, once a tick. What it keeps between ticks stays on the FcBotContacts object.

use crate::any_dict::AnySet as _;
use crate::bot_contact_table::GSSimBotContactTable;
#[cfg(feature = "contacts")]
use crate::contacts::GSSimBotContacts;
use crate::names::read_dict;
use godot::builtin::AnyArray;
use godot::prelude::*;

use super::bot_commands::count;
use super::bots::{GSSimFcBotTick, longs};
use super::{as_object, int, object};

/// What `GSBotWorld.set_rows` takes after the version.
pub(super) type Rows = [Variant; 7];

#[cfg(not(feature = "contacts"))]
impl GSSimFcBotTick {
    pub(super) fn build_contacts(
        &self,
        _world: &mut Gd<Object>,
        _of: Gd<Object>,
        _players: &Variant,
        _tick: i64,
        _heights: (f64, f64),
        _teams: bool,
    ) -> Option<Rows> {
        None
    }
    pub(super) fn tier_rows(
        &self,
        _of: &Gd<Object>,
        _brains: &Variant,
        _tick: i64,
    ) -> Option<[Variant; 4]> {
        None
    }
}

impl GSSimFcBotTick {
    /// `world`'s contacts for `players`, with their row table; the columns for its senses. None, with the contacts and
    /// the players cleared, without the library or when it refuses the players.
    #[cfg(feature = "contacts")]
    pub(super) fn build_contacts(
        &self,
        world: &mut Gd<Object>,
        mut of: Gd<Object>,
        players: &Variant,
        tick: i64,
        (eye, aim): (f64, f64),
        teams: bool,
    ) -> Option<Rows> {
        let id = world.instance_id().to_i64();
        if id != int(&of.get("_g_world")) || *players != of.get("_g_players") {
            self.gather_players(world, &mut of, players);
        }
        let contacts: VarArray = of.get("_g_contacts").try_to().ok()?;
        let list: VarArray = of.get("_g_list").try_to().ok()?;
        let fresh = of.get("_arms_fresh").booleanize();
        let launch = list
            .iter_shared()
            .find_map(|p| {
                let player = as_object(&p)?;
                let controller = object(&player, "controller")?;
                object(&controller, "tunables")
            })
            .or_else(|| object(world, "_tunables"))
            .is_some_and(|t| t.get("launch_enabled").booleanize());
        let lap = self.lap_start();
        let mut sim = of.get("_sim").try_to::<Gd<GSSimBotContacts>>().ok()?;
        let wrote = sim.bind_mut().gather(
            list.clone(),
            contacts.clone(),
            teams,
            eye,
            aim,
            launch,
            true,
            fresh,
        );
        let lap = self.lap("bcg_gather", lap);
        if wrote < 0 {
            self.error("bot contacts: gs-sim's gather refused these players");
            of.set("_arms_fresh", &false.to_variant());
            of.set("_g_world", &0_i64.to_variant());
            return None;
        }
        let n = contacts.len() as i64;
        let mut script = self.script("contacts");
        count(&mut script, "built", 1);
        count(&mut script, "resident_ticks", 1);
        count(&mut script, "resident_wrote", wrote);
        count(&mut script, "resident_kept", n - wrote);
        let lap = self.lap("bcg_filled", lap);
        let moved = sim.bind().gather_arm_rows().len() as i64;
        count(&mut script, "arm_rows_kept", n - moved);
        // The world is asked only to rate or class a weapon it has not seen.
        let armed = sim.bind_mut().arm(
            list,
            contacts.clone(),
            self.constant("weapon_def").try_to().ok(),
            world
                .get("_rater")
                .try_to()
                .unwrap_or_else(|_| Callable::invalid()),
            Callable::from_object_method(world, "_class_of"),
            fresh,
        );
        if armed {
            count(&mut script, "armed", 1);
        } else {
            self.error("bot contacts: gs-sim's arm declined these weapons");
        }
        of.set("_arms_fresh", &armed.to_variant());
        let lap = self.lap("bcg_arm", lap);
        let ids = of.get("_g_ids").try_to::<PackedInt64Array>().ok()?;
        let table = of.get("_table").try_to::<Gd<GSSimBotContactTable>>().ok()?;
        let columns = sim.bind();
        GSSimBotContactTable::take(
            table.clone(),
            tick,
            contacts.clone(),
            ids.clone(),
            columns.positions(),
            columns.velocities(),
            columns.floats(),
            columns.teams(),
            columns.flags(),
            columns.points(),
            columns.eyes(),
            columns.alive(),
        );
        world.set("contact_table", &table.to_variant());
        of.set("_tabled_tick", &tick.to_variant());
        of.set("_tabled_ids", &ids.to_variant());
        count(&mut script, "tabled", 1);
        let lap = self.lap("bcg_table", lap);
        let rows = [
            contacts.to_variant(),
            ids.to_variant(),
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
    #[cfg(feature = "contacts")]
    fn gather_players(&self, world: &Gd<Object>, of: &mut Gd<Object>, players: &Variant) {
        let Ok(players) = players.try_to::<AnyArray>() else {
            return;
        };
        let mut by_id = read_dict(world, &StringName::from("_by_id"));
        let mut by_player = read_dict(of, &StringName::from("_g_by_player"));
        let mut contacts = VarArray::new();
        let mut list = VarArray::new();
        by_player.clear();
        of.set("_g_world", &world.instance_id().to_i64().to_variant());
        of.set("_g_players", &players.duplicate_shallow().to_variant());
        let mut ids = PackedInt64Array::new();
        for player in players.iter_shared() {
            let Some(id) = as_object(&player).map(|p| p.get("player_id")) else {
                continue;
            };
            let contact = by_id.get(&id).unwrap_or_else(|| {
                let made = self.script("contact").call("new", &[]);
                if let Some(mut contact) = as_object(&made) {
                    contact.set("id", &id);
                }
                by_id.set(&id, &made);
                made
            });
            contacts.push(&contact);
            list.push(&player);
            by_player.set(&id, &player);
            ids.push(int(&id));
        }
        of.set("_g_list", &list.to_variant());
        of.set("_g_contacts", &contacts.to_variant());
        let mut world = world.clone();
        world.set("_contacts", &contacts.to_variant());
        world.set("_players", &by_player.to_variant());
        // A new array each time: the world's table rebuilds its id index only when it is handed another one.
        of.set("_g_ids", &ids.to_variant());
    }

    /// The live people's eyes and views and the live bots' ids and positions, from the table filled at `tick`.
    #[cfg(feature = "contacts")]
    pub(super) fn tier_rows(
        &self,
        of: &Gd<Object>,
        brains: &Variant,
        tick: i64,
    ) -> Option<[Variant; 4]> {
        let mut sim = of.get("_sim").try_to::<Gd<GSSimBotContacts>>().ok()?;
        if tick != int(&of.get("_tabled_tick")) {
            return None;
        }
        let got = sim.bind_mut().world_rows(
            of.get("_tabled_ids").try_to().ok()?,
            longs(brains),
            true,
            0.0,
        );
        if got.len() != 7 {
            self.error("bot contacts: gs-sim's world_rows does not fit this table");
            return None;
        }
        Some([got.at(0), got.at(1), got.at(2), got.at(3)])
    }
}
