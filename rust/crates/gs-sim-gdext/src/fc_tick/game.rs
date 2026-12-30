//! The game tick's walks: the jail button, posted shots, the round freeze, the map's hurt and locker pulses, warmup
//! respawns and the roster lists.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{alive, as_object, float, int, object, path, player, vec3};

/// Fatal Contact's game tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickGame {}

#[godot_api]
impl GSSimFcTickGame {
    /// The id that pressed the jail's button this tick, `-1` when nobody did.
    #[func]
    fn sweep_jail(
        &self,
        game: Gd<Object>,
        mut zone: Gd<Object>,
        mut jail: Gd<Object>,
        table: Variant,
        tick: i64,
    ) -> i64 {
        crate::calls::hit("GSSimFcTickGame.sweep_jail");
        let area = jail.call("button_box", &[]);
        let Ok(area) = area.try_to::<Aabb>() else {
            return -1;
        };
        let near = zone.call("near_box", &[area.to_variant(), table]);
        let Ok(near) = near.try_to::<PackedInt64Array>() else {
            return -1;
        };
        let players = game.get("_players");
        for &id in near.as_slice() {
            let Some(mut who) = player(&players, id) else {
                continue;
            };
            if !who.call("is_alive", &[]).booleanize() {
                continue;
            }
            let Some(state) = path(&who, &["controller", "state"]) else {
                continue;
            };
            if area.contains_point(vec3(&state.get("position")))
                && jail.call("press", &[tick.to_variant()]).booleanize()
            {
                return id;
            }
        }
        -1
    }

    /// The posted shots flushed and counted. The frame probe and the weapon census are fed only while they are on.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn flush_posts(
        &self,
        mut game: Gd<Object>,
        mut posts: Gd<Object>,
        post_native: Variant,
        shots: Variant,
        outcome: Variant,
        mut hull_grid: Gd<Object>,
        mut probe: Gd<Object>,
        mut census: Gd<Object>,
    ) {
        crate::calls::hit("GSSimFcTickGame.flush_posts");
        if int(&posts.call("waiting", &[])) == 0 {
            return;
        }
        let flushes = int(&hull_grid.get("post_flushes"));
        hull_grid.set("post_flushes", &(flushes + 1).to_variant());
        let posted = posts.call("flush", &[game.to_variant(), post_native, shots, outcome]);
        let Ok(posted) = posted.try_to::<PackedInt64Array>() else {
            return;
        };
        let posted = posted.as_slice();
        if posted.len() < 8 {
            return;
        }
        for (name, by) in [
            ("post_outcome_fast_count", posted[0]),
            ("post_outcome_full_count", posted[1]),
            ("post_outcome_shots", posted[2]),
        ] {
            let now = int(&game.get(name));
            game.set(name, &(now + by).to_variant());
        }
        let key = |name: &str| StringName::from(name).to_variant();
        probe.call("add_spent", &[key("p_weapons"), posted[6].to_variant()]);
        if probe.get("fine").booleanize() {
            let now = godot::classes::Time::singleton().get_ticks_usec() as i64;
            probe.call("lap", &[key("tf_rows"), (now - posted[5]).to_variant()]);
            probe.call("lap", &[key("tf_post"), (now - posted[7]).to_variant()]);
        }
        if census.get("on").booleanize() {
            probe.call("count", &[key("wc_flush")]);
            probe.call("add_spent", &[key("pwx_batch_run"), posted[6].to_variant()]);
            probe.call(
                "count",
                &[key("wc_joined"), (posted[3] - posted[4]).to_variant()],
            );
            probe.call("count", &[key("wc_declined"), posted[4].to_variant()]);
            if let Ok(declined) = posts.call("turned_down", &[]).try_to::<AnyArray>() {
                for who in declined.iter_shared() {
                    census.call("not_joined", &[who]);
                }
            }
        }
    }

    /// Holds or releases players as the round's freeze asks. What freezing does to one is the game's own method.
    #[func]
    fn sync_round_freeze(&self, mut game: Gd<Object>) {
        crate::calls::hit("GSSimFcTickGame.sync_round_freeze");
        let want = game.call("round_frozen", &[]).booleanize();
        game.set("_round_frozen_want", &want.to_variant());
        let held = game.get("_round_frozen_ids");
        if !want && held.call("is_empty", &[]).booleanize() {
            return;
        }
        let Some(mut table) = as_object(&game.call("state_table", &[])) else {
            return;
        };
        let mut ids = PackedInt64Array::new();
        if let Ok(keys) = held.call("keys", &[]).try_to::<AnyArray>() {
            for key in keys.iter_shared() {
                ids.push(int(&key));
            }
        }
        let moves = table.call("hold_moves", &[ids.to_variant(), want.to_variant()]);
        let Ok(moves) = moves.try_to::<PackedInt64Array>() else {
            return;
        };
        let players = game.get("_players");
        for &id in moves.as_slice() {
            let Some(who) = player(&players, id) else {
                continue;
            };
            let args = [id.to_variant(), who.to_variant()];
            if want && alive(&who) {
                game.call("_freeze_for_round", &args);
            } else if held.call("has", &[id.to_variant()]).booleanize() {
                game.call("_release_from_round", &args);
            }
        }
    }

    /// Everything after the players and their shots ([`super::world_pass`]).
    #[func]
    fn world(&self, game: Gd<Object>, shots: Variant, delta: f64, probe: Gd<Object>, noclip: i64) {
        crate::calls::hit("GSSimFcTickGame.world");
        super::world_pass::run(self, game, shots, delta, probe, noclip);
    }

    /// The toys against the players, then their own tick.
    #[func]
    fn advance_toys(&self, game: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcTickGame.advance_toys");
        super::world_pass::advance_toys(game, delta);
    }

    /// The tick's shots against the toys.
    #[func]
    fn shoot_toys(&self, game: Gd<Object>, shots: Variant) {
        crate::calls::hit("GSSimFcTickGame.shoot_toys");
        super::world_pass::shoot_toys(game, shots);
    }

    /// The motor batch's close: its held events, then its counters.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn close_batch(
        &self,
        events: Gd<Object>,
        ids: Variant,
        players: Variant,
        dispatch: Gd<Object>,
        batch: Gd<Object>,
        grid: Gd<Object>,
        probe: Gd<Object>,
        fine: bool,
        since: i64,
    ) {
        crate::calls::hit("GSSimFcTickGame.close_batch");
        super::world_pass::close_batch(
            events, ids, players, dispatch, batch, grid, probe, fine, since,
        );
    }

    /// The map's hurt volumes: what each pulse does is the game's `_hurt_pulse`.
    #[func]
    pub(super) fn hurt(
        &self,
        mut game: Gd<Object>,
        mut pulses: Gd<Object>,
        volumes: Variant,
        noclip: i64,
    ) {
        crate::calls::hit("GSSimFcTickGame.hurt");
        let tick = game.get("_tick");
        let table = game.call("state_table", &[]);
        let due = pulses.call(
            "due",
            &[volumes, table, tick.clone(), game.get("tick_rate")],
        );
        let Ok(due) = due.try_to::<PackedInt64Array>() else {
            return;
        };
        let players = game.get("_players");
        for pair in due.as_slice().as_chunks::<2>().0 {
            let (id, volume) = (pair[0], pair[1]);
            let Some(who) = player(&players, id) else {
                continue;
            };
            if volume >= 0 {
                game.call("_hurt_pulse", &[who.to_variant(), volume.to_variant()]);
                continue;
            }
            let Some(state) = path(&who, &["controller", "state"]) else {
                continue;
            };
            if !alive(&who) || int(&state.get("mode")) == noclip {
                continue;
            }
            let team = game.call("team_of", &[id.to_variant()]);
            let at = pulses.call(
                "at",
                &[
                    id.to_variant(),
                    team,
                    state.get("position"),
                    state.get("crouch_fraction"),
                    tick.clone(),
                ],
            );
            if let Ok(at) = at.try_to::<PackedInt64Array>() {
                for &volume in at.as_slice() {
                    game.call("_hurt_pulse", &[who.to_variant(), volume.to_variant()]);
                }
            }
        }
    }

    /// The map's lockers: full health and ammo for whoever stands in one.
    #[func]
    pub(super) fn regen(
        &self,
        mut game: Gd<Object>,
        mut pulses: Gd<Object>,
        volumes: Variant,
        noclip: i64,
    ) {
        crate::calls::hit("GSSimFcTickGame.regen");
        let tick = game.get("_tick");
        let table = game.call("state_table", &[]);
        let due = pulses.call(
            "due",
            &[volumes, table, tick.clone(), game.get("tick_rate")],
        );
        let Ok(due) = due.try_to::<PackedInt64Array>() else {
            return;
        };
        let players = game.get("_players");
        for pair in due.as_slice().as_chunks::<2>().0 {
            let (id, volume) = (pair[0], pair[1]);
            let Some(mut who) = player(&players, id) else {
                continue;
            };
            let Some(mut health) = object(&who, "health") else {
                continue;
            };
            if !health.get("alive").booleanize() {
                continue;
            }
            if volume < 0 {
                let Some(state) = path(&who, &["controller", "state"]) else {
                    continue;
                };
                if int(&state.get("mode")) == noclip {
                    continue;
                }
                let team = game.call("team_of", &[id.to_variant()]);
                let at = pulses.call(
                    "at",
                    &[
                        id.to_variant(),
                        team,
                        state.get("position"),
                        state.get("crouch_fraction"),
                        tick.clone(),
                    ],
                );
                if at
                    .try_to::<PackedInt64Array>()
                    .map_or(true, |at| at.is_empty())
                {
                    continue;
                }
            }
            let most = float(&health.get("max_health"));
            health.call("heal", &[most.to_variant()]);
            who.call("refill_ammo", &[1.0.to_variant()]);
        }
    }

    /// Respawns that fell due while the match warms up.
    #[func]
    fn respawn_in_warmup(&self, mut game: Gd<Object>, warmup: i64) {
        crate::calls::hit("GSSimFcTickGame.respawn_in_warmup");
        let Some(mut match_node) = object(&game, "match_node") else {
            return;
        };
        if int(&match_node.get("state")) != warmup {
            return;
        }
        let Some(mut respawns) = object(&match_node, "respawns") else {
            return;
        };
        if int(&respawns.call("waiting_count", &[])) == 0 {
            return;
        }
        let tick = game.get("_tick");
        let Ok(ready) = respawns
            .call("take_ready", std::slice::from_ref(&tick))
            .try_to::<AnyArray>()
        else {
            return;
        };
        let Some(mut scoreboard) = object(&match_node, "scoreboard") else {
            return;
        };
        for key in ready.iter_shared() {
            let Some(record) = as_object(&scoreboard.call("find", std::slice::from_ref(&key)))
            else {
                continue;
            };
            if record.get("present").booleanize() && !record.get("spectating").booleanize() {
                let spawn = match_node.call("choose_spawn", &[key.clone(), tick.clone()]);
                game.call("_on_respawn_due", &[key, spawn, tick.clone()]);
            }
        }
    }

    /// Fills the roster lists in id order, in place.
    #[func]
    fn ensure_roster(&self, mut game: Gd<Object>, mut hull_grid: Gd<Object>) {
        crate::calls::hit("GSSimFcTickGame.ensure_roster");
        if !game.get("_roster_dirty").booleanize() {
            return;
        }
        let roster = game.get("_roster");
        let at = game.get("_roster_at");
        let players = game.get("_players");
        roster.call("clear", &[]);
        at.call("clear", &[]);
        let mut ids: Vec<i64> = players
            .call("keys", &[])
            .try_to::<AnyArray>()
            .map(|keys| keys.iter_shared().map(|key| int(&key)).collect())
            .unwrap_or_default();
        ids.sort_unstable();
        let mut packed = PackedInt64Array::new();
        for (row, &id) in ids.iter().enumerate() {
            packed.push(id);
            at.call("set", &[id.to_variant(), (row as i64).to_variant()]);
            roster.call("append", &[players.call("get", &[id.to_variant()])]);
        }
        game.set("_roster_ids", &packed.to_variant());
        game.set("_roster_dirty", &false.to_variant());
        let generation = int(&game.get("_roster_gen"));
        game.set("_roster_gen", &(generation + 1).to_variant());
        hull_grid.set("live", &false.to_variant());
    }
}
