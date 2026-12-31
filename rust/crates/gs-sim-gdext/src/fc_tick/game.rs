//! The game tick's walks: the jail button, posted shots, the round freeze, the map's hurt and locker pulses, warmup
//! respawns and the roster lists.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::probe::Probe;
use super::{alive, as_object, float, int, object, path, player, vec3};
use crate::stock::Stock;

static JAIL: Stock = Stock::new("fc_jail.gd", &["button_box"]);

/// `fc_jail.gd`'s `button_box`: the pit that holds the button, the last one while none is named.
fn button_box(jail: &mut Gd<Object>) -> Option<Aabb> {
    if JAIL.own(jail) != 0 || !JAIL.extends(jail) {
        return jail.call("button_box", &[]).try_to().ok();
    }
    let pits = jail.get("_pits").try_to::<AnyArray>().ok()?;
    let index = int(&jail.get("button_index"));
    let index = if index < 0 {
        index + pits.len() as i64
    } else {
        index
    };
    let pit = pits.get(usize::try_from(index).ok()?)?;
    let pit = pit.try_to::<AnyDictionary>().ok()?;
    pit.get("box")?.try_to().ok()
}

/// Fatal Contact's game tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickGame {}

#[godot_api]
impl GSSimFcTickGame {
    /// The id that pressed the jail's button this tick, `-1` when nobody did.
    #[func]
    pub(super) fn sweep_jail(
        &self,
        game: Gd<Object>,
        mut jail: Gd<Object>,
        table: Variant,
        tick: i64,
    ) -> i64 {
        crate::calls::hit("GSSimFcTickGame.sweep_jail");
        let Some(area) = button_box(&mut jail) else {
            return -1;
        };
        let near = crate::fc_server::near::in_box(&table, area);
        let players = game.get("_players");
        for &id in near.as_slice() {
            let Some(mut who) = player(&players, id) else {
                continue;
            };
            if !super::who::living(&mut who) {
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
    pub(super) fn flush_posts(
        &self,
        mut game: Gd<Object>,
        posts: Gd<Object>,
        post_native: Variant,
        shots: Variant,
        outcome: Variant,
        mut hull_grid: Gd<Object>,
        probe: Gd<Object>,
        mut census: Gd<Object>,
    ) {
        crate::calls::hit("GSSimFcTickGame.flush_posts");
        #[cfg(all(feature = "players", feature = "present"))]
        let Ok(posts) = posts.try_cast::<crate::fatal_contact::posts::GSSimFcPosts>() else {
            return;
        };
        #[cfg(all(feature = "players", feature = "present"))]
        let waiting = posts.bind().waiting();
        #[cfg(not(all(feature = "players", feature = "present")))]
        let mut posts = posts;
        #[cfg(not(all(feature = "players", feature = "present")))]
        let waiting = int(&posts.call("waiting", &[]));
        if waiting == 0 {
            return;
        }
        let flushes = int(&hull_grid.get("post_flushes"));
        hull_grid.set("post_flushes", &(flushes + 1).to_variant());
        #[cfg(all(feature = "players", feature = "present"))]
        let posted = {
            let Ok(native) = post_native.try_to::<Gd<Object>>() else {
                return;
            };
            let Ok(shots) = shots.try_to::<AnyArray>() else {
                return;
            };
            posts
                .bind()
                .flush(game.clone(), native, shots, outcome.booleanize())
        };
        #[cfg(not(all(feature = "players", feature = "present")))]
        let Ok(posted) = posts
            .call("flush", &[game.to_variant(), post_native, shots, outcome])
            .try_to::<PackedInt64Array>()
        else {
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
        let mut probe = Probe::new(probe);
        probe.add_spent(&"p_weapons".into(), posted[6]);
        if probe.fine {
            let now = Probe::now();
            probe.lap("tf_rows", now - posted[5]);
            probe.lap("tf_post", now - posted[7]);
        }
        if census.get("on").booleanize() {
            probe.count("wc_flush", 1.to_variant());
            probe.add_spent(&"pwx_batch_run".into(), posted[6]);
            probe.count("wc_joined", (posted[3] - posted[4]).to_variant());
            probe.count("wc_declined", posted[4].to_variant());
            #[cfg(all(feature = "players", feature = "present"))]
            let declined = posts.bind().turned_down();
            #[cfg(not(all(feature = "players", feature = "present")))]
            let declined = posts
                .call("turned_down", &[])
                .try_to::<VarArray>()
                .unwrap_or_default();
            for who in declined.iter_shared() {
                census.call("not_joined", &[who]);
            }
        }
    }

    /// Whether combat is held: a countdown that freezes, or a round that is over.
    #[func]
    fn round_frozen(&self, game: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcTickGame.round_frozen");
        super::asks::frozen(&game)
    }

    /// Holds or releases players as the round's freeze asks. What freezing does to one is the game's own method.
    #[func]
    pub(super) fn sync_round_freeze(&self, mut game: Gd<Object>) {
        crate::calls::hit("GSSimFcTickGame.sync_round_freeze");
        let want = super::asks::frozen(&game);
        game.set("_round_frozen_want", &want.to_variant());
        let held = game.get("_round_frozen_ids");
        if !want && held.call("is_empty", &[]).booleanize() {
            return;
        }
        let Some(mut table) = as_object(&super::table(&game)) else {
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
            let hold = want && alive(&who);
            let _done = super::who::hold(&game, id, &who, hold);
        }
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
        let table = super::table(&game);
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
            let team = super::who::side(&mut game, id);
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
        let table = super::table(&game);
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
                let team = super::who::side(&mut game, id);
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
    pub(super) fn respawn_in_warmup(&self, mut game: Gd<Object>, warmup: i64) {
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
    pub(super) fn ensure_roster(&self, mut game: Gd<Object>, mut hull_grid: Gd<Object>) {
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
