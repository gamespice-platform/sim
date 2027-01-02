//! A running game's tick-counted values moved to a new tick rate, in place: stamps keep their distance from now in
//! seconds, durations their length and per-tick amounts their amount per second. Members are read by name, and one an
//! addon does not have is skipped.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{as_object, float, int, object, path};

type Obj = Gd<Object>;

/// The values that mean "never", which stay as they are.
const NEVER: i64 = -1;
const LONG_AGO: i64 = -1_000_000;

/// One rate change: the tick it happens on, new rate over old, and the new rate.
#[derive(Clone, Copy)]
struct Change {
    now: i64,
    r: f64,
    rate: i64,
}

fn scaled(ticks: i64, r: f64) -> i64 {
    (ticks as f64 * r).round() as i64
}

fn whole_of(v: &Variant) -> Option<i64> {
    (v.get_type() == VariantType::INT).then(|| int(v))
}

/// The live objects of an array, or of a dictionary's values.
fn items(list: &Variant) -> Vec<Obj> {
    let list = if list.get_type() == VariantType::DICTIONARY {
        list.call("values", &[])
    } else {
        list.clone()
    };
    list.try_to::<AnyArray>()
        .map(|list| list.iter_shared().filter_map(|v| as_object(&v)).collect())
        .unwrap_or_default()
}

/// Rewrites every value of a dictionary, typed or not.
fn each(table: &Variant, change: impl Fn(&Variant) -> Variant) {
    if table.get_type() != VariantType::DICTIONARY {
        return;
    }
    let Ok(keys) = table.call("keys", &[]).try_to::<AnyArray>() else {
        return;
    };
    for key in keys.iter_shared() {
        let value = change(&table.call("get", std::slice::from_ref(&key)));
        table.call("set", &[key, value]);
    }
}

fn set_rate(of: Option<Obj>, rate: i64) {
    if let Some(mut of) = of {
        of.set("tick_rate", &rate.to_variant());
    }
}

impl Change {
    fn moved(self, stamp: i64) -> i64 {
        if stamp == NEVER || stamp <= LONG_AGO {
            stamp
        } else {
            self.now + scaled(stamp - self.now, self.r)
        }
    }

    fn stamp(self, of: &mut Obj, names: &[&str]) {
        for name in names {
            if let Some(at) = whole_of(&of.get(*name)) {
                of.set(*name, &self.moved(at).to_variant());
            }
        }
    }

    fn span(self, of: &mut Obj, names: &[&str]) {
        for name in names {
            let v = of.get(*name);
            if let Some(ticks) = whole_of(&v) {
                if ticks > 0 {
                    of.set(*name, &scaled(ticks, self.r).max(1).to_variant());
                }
            } else if v.get_type() == VariantType::FLOAT {
                of.set(*name, &(float(&v) * self.r).to_variant());
            }
        }
    }

    fn stamps(self, table: &Variant) {
        each(table, |v| self.moved(int(v)).to_variant());
    }

    fn scale_all(self, table: &Variant) {
        each(table, |v| ((float(v) * self.r).round() as i64).to_variant());
    }

    /// Every player's weapon clocks, on the tick the players are simulated at.
    fn arms(self, game: &Obj) {
        for p in items(&game.get("_players")) {
            if let Some(mut arsenal) = object(&p, "arsenal") {
                self.stamp(
                    &mut arsenal,
                    &[
                        "_buffer_until",
                        "_next_use_tick",
                        "_switch_done_tick",
                        "_reload_done_tick",
                        "_charge_started",
                    ],
                );
                self.span(&mut arsenal, &["_held_ticks"]);
            }
            if let Some(mut rig) = object(&p, "weapons") {
                self.stamp(
                    &mut rig,
                    &[
                        "_bash_ready_tick",
                        "_last_tick",
                        "_reload_started",
                        "_switch_started",
                        "_charge_started",
                    ],
                );
                self.span(&mut rig, &["_aim_ticks", "_reload_ticks", "_switch_ticks"]);
            }
        }
    }

    fn health(self, health: &mut Obj) {
        self.stamp(health, &["last_damage_tick", "invulnerable_until_tick"]);
    }

    fn players(self, game: &Obj) {
        for p in items(&game.get("_players")) {
            if let Some(mut health) = object(&p, "health") {
                self.health(&mut health);
            }
            if let Some(mut row) = object(&p, "state_row") {
                row.call("push_vitals", &[]);
            }
        }
        self.stamps(&game.get("_spawned_tick"));
        self.stamps(&game.get("_fired_tick"));
        if let Some(stomp) = object(game, "stomp") {
            self.stamps(&stomp.get("_last_tick"));
        }
        let Some(horde) = object(game, "horde") else {
            return;
        };
        for npc in items(&horde.get("_by_entity")) {
            let health = object(&npc, "node")
                .and_then(|node| node.try_cast::<Node>().ok())
                .and_then(|node| node.get_node_or_null("Health"));
            if let Some(health) = health {
                let mut health = health.upcast::<Object>();
                health.call("set_tick_rate", vslice![self.rate]);
                self.health(&mut health);
            }
        }
    }

    fn round(self, game: &Obj) {
        let Some(mut round) = object(game, "match_node") else {
            return;
        };
        set_rate(object(&round, "config"), self.rate);
        // Negative is legal here: the round began more new-rate ticks ago than the counter holds.
        let since = int(&round.get("state_since_tick"));
        let since = self.now + scaled(since - self.now, self.r);
        round.set("state_since_tick", &since.to_variant());
        if let Some(mut respawns) = object(&round, "respawns") {
            respawns.call("set_tick_rate", vslice![self.rate]);
            self.stamps(&respawns.get("_waiting"));
        }
        if let Some(board) = object(&round, "scoreboard") {
            for mut record in items(&board.get("_records")) {
                self.stamp(&mut record, &["last_active_tick"]);
            }
        }
    }

    fn combat(self, game: &Obj) {
        for name in ["combat", "bullet_bridge"] {
            let Some(of) = object(game, name) else {
                continue;
            };
            set_rate(object(&of, "config"), self.rate);
            set_rate(Some(of), self.rate);
        }
        if let Some(mut knives) = object(game, "knives") {
            knives.set("tick_rate", &self.rate.to_variant());
            self.span(&mut knives, &["glide_sync_ticks"]);
            for mut knife in items(&knives.get("_live")) {
                self.span(&mut knife, &["age"]);
            }
        }
        let Some(mut projectiles) = object(game, "projectiles") else {
            return;
        };
        // One spawn record can be shared by many projectiles.
        let mut done = Vec::new();
        for mut flying in items(&projectiles.get("_live")) {
            self.span(&mut flying, &["age_ticks"]);
            if let Some(mut spawn) = object(&flying, "spawn")
                && !done.contains(&spawn.instance_id())
            {
                done.push(spawn.instance_id());
                self.span(&mut spawn, &["fuse_ticks", "life_ticks"]);
            }
        }
        projectiles.call("times_changed", &[]);
    }

    fn spawns(self, game: &Obj) {
        let Some(stack) = object(game, "player_stack") else {
            return;
        };
        for names in [
            ["physics", "profile"],
            ["roster", "config"],
            ["teams", "policy"],
        ] {
            set_rate(path(&stack, &names), self.rate);
        }
        let Some(mut spawns) = object(&stack, "spawns") else {
            return;
        };
        spawns.set("tick_rate", &self.rate.to_variant());
        self.stamps(&spawns.get("_respawn_at"));
        self.stamp(&mut spawns, &["_next_wave_tick"]);
        if let Some(mut rules) = object(&spawns, "rules") {
            self.span(&mut rules, &["cooldown_ticks"]);
        }
        for mut site in items(&spawns.get("_sites")) {
            self.stamp(&mut site, &["last_used_tick"]);
            self.span(&mut site, &["cooldown_ticks"]);
        }
        if let Some(protection) = object(&spawns, "protection") {
            self.stamps(&protection.get("_until"));
            set_rate(Some(protection), self.rate);
        }
    }

    fn objectives(self, game: &Obj) {
        let Some(layer) = object(game, "objectives") else {
            return;
        };
        if let Some(mut ctf) = object(&layer, "ctf") {
            ctf.set("tick_rate", &self.rate.to_variant());
            self.span(&mut ctf, &["live_ticks"]);
        }
        let Some(manager) = object(&layer, "manager") else {
            return;
        };
        let Some(list) = object(&manager, "objectives") else {
            return;
        };
        if let Some(mut rules) = object(&manager, "rules") {
            self.span(
                &mut rules,
                &[
                    "deteriorate_ticks",
                    "capture_recovery_ticks",
                    "payload_recede_overtime_ticks",
                ],
            );
        }
        let mut done = Vec::new();
        for mut goal in items(&list.get("objectives")) {
            if let Some(mut def) = object(&goal, "def")
                && !done.contains(&def.instance_id())
            {
                done.push(def.instance_id());
                self.span(
                    &mut def,
                    &[
                        "capture_ticks",
                        "bomb_plant_ticks",
                        "bomb_fuse_ticks",
                        "bomb_defuse_ticks",
                        "bomb_defuse_kit_ticks",
                        "payload_recede_ticks",
                        "flag_return_ticks",
                        "flag_pickup_delay_ticks",
                        "holdout_ticks",
                    ],
                );
                let speed = def.get("payload_speed");
                if speed.get_type() == VariantType::FLOAT {
                    def.set("payload_speed", &(float(&speed) / self.r).to_variant());
                }
            }
            self.span(
                &mut goal,
                &[
                    "_remaining",
                    "_total",
                    "_actor_ticks",
                    "_actor_total",
                    "_fuse_left",
                    "return_left",
                    "pickup_delay_left",
                    "_idle_ticks",
                ],
            );
            // Unset is 0 here.
            if whole_of(&goal.get("_recovery_until")).is_some_and(|at| at > 0) {
                self.stamp(&mut goal, &["_recovery_until"]);
            }
            each(&goal.get("clocks"), |v| (float(v) * self.r).to_variant());
        }
    }

    fn effects(self, game: &Obj) {
        let Some(manager) = path(game, &["effects", "manager"]) else {
            return;
        };
        for mut def in items(&manager.get("_defs")) {
            self.span(
                &mut def,
                &["duration_ticks", "max_duration_ticks", "tick_interval"],
            );
        }
        for state in items(&manager.get("_states")) {
            for mut one in items(&state.get("instances")) {
                self.stamp(&mut one, &["expires_at", "applied_at", "next_periodic"]);
            }
        }
        for mut downed in items(&manager.get("_downed")) {
            self.stamp(&mut downed, &["down_at"]);
        }
        self.stamps(&manager.get("_temp_at"));
        if let Some(mut rules) = object(&manager, "rules") {
            let decay = float(&rules.get("temp_decay_per_tick")) / self.r;
            rules.set("temp_decay_per_tick", &decay.to_variant());
            rules.set("temp_grace_ticks", &self.rate.to_variant());
        }
    }

    fn drops(self, game: &Obj) {
        let Some(mut drops) = object(game, "drops") else {
            return;
        };
        drops.set("_tick_rate", &self.rate.to_variant());
        each(&drops.get("_live"), |entry| {
            let at = int(&entry.call("get", vslice!["expires", 0]));
            entry.call("set", vslice!["expires", self.moved(at)]);
            entry.clone()
        });
        if drops.has_method("resync_expiry") {
            drops.call("resync_expiry", &[]);
        }
        let Some(mut field) = object(&drops, "field") else {
            return;
        };
        field.set("tick_rate", &self.rate.to_variant());
        for mut pickup in items(&field.call("get_children", &[])) {
            if pickup.has_method("set_tick_rate") {
                pickup.call("set_tick_rate", vslice![self.rate]);
                self.stamp(&mut pickup, &["respawn_tick"]);
            }
        }
    }

    /// The map's jail, and its entity I/O: gs-map counts its own ticks, so its whole time axis is scaled.
    fn map(self, game: &Obj) {
        if let Some(mut jail) = path(game, &["map", "jail"]) {
            self.stamp(&mut jail, &["opened_at"]);
            self.span(&mut jail, &["open_ticks", "cooldown_ticks"]);
        }
        let Some(mut io) = path(game, &["map_io", "world", "io"]) else {
            return;
        };
        io.set("rate", &self.rate.to_variant());
        let now = (float(&io.get("now")) * self.r).round() as i64;
        io.set("now", &now.to_variant());
        if let Ok(queue) = io.get("_queue").try_to::<AnyArray>() {
            for event in queue.iter_shared() {
                let due = float(&event.call("get", vslice!["due", 0]));
                event.call("set", vslice!["due", (due * self.r).round() as i64]);
            }
        }
        for mut entity in items(&io.get("entities")) {
            for name in ["_t0", "_blocked_until", "_pose_tick", "ends", "_left"] {
                if let Some(at) = whole_of(&entity.get(name)).filter(|at| *at > 0) {
                    entity.set(name, &scaled(at, self.r).to_variant());
                }
            }
            self.scale_all(&entity.get("_hurt_at"));
        }
        if let Some(used) = path(game, &["map_io", "use"]) {
            self.scale_all(&used.get("_next_ok"));
        }
    }

    /// The setup phase: the lock on the objectives, in game ticks, and the map's own round clocks.
    fn setup(self, game: &mut Obj) {
        self.stamp(game, &["setup_until"]);
        let Some(mut rounds) = path(game, &["map_io", "rounds"]) else {
            return;
        };
        rounds.call("rescale", vslice![self.r]);
        if let Some(mut world) = path(game, &["map_io", "world"]) {
            let steps = (int(&game.get("tick_rate")) / 4).max(1);
            world.set("touch_interval_steps", &steps.to_variant());
        }
    }

    fn recorders(self, game: &Obj) {
        let rate = (self.rate as f64).to_variant();
        if let Some(mut rides) = object(game, "surf_rides") {
            rides.set("tick_rate", &rate);
            if let Some(mut recorder) = object(&rides, "recorder") {
                recorder.set("tick_rate", &rate);
            }
        }
        if let Some(mut stats) = object(game, "demo_stats") {
            stats.set("tick_rate", &rate);
            self.stamps(&stats.get("_fight_until"));
        }
    }

    fn minds(self, bridge: &Obj) {
        for mut mind in items(&bridge.get("_bot_minds")) {
            // A mind the bot table holds is rescaled here, then handed over again.
            if !mind.get("held").is_nil() {
                mind.call("take_back", &[]);
            }
            self.stamp(
                &mut mind,
                &[
                    "throw_at",
                    "throw_cook_from",
                    "door_until",
                    "last_think_tick",
                ],
            );
        }
        if let Some(view) = object(bridge, "killview") {
            self.stamps(&view.get("_held"));
            set_rate(Some(view), self.rate);
        }
    }
}

/// `player_tick` is the tick the players are simulated at, where that is not the game's (negative for the game's).
pub(super) fn apply(game: &mut Obj, old: i64, rate: i64, minds: Option<Obj>, player_tick: i64) {
    if old <= 0 || rate <= 0 || old == rate {
        return;
    }
    let now = int(&game.call("current_tick", &[]));
    let change = Change {
        now,
        r: rate as f64 / old as f64,
        rate,
    };
    // Clocks kept in seconds (blinds, smoke, killview) read on: see `FcGame.sim_sec`.
    let shift =
        float(&game.get("clock_shift")) + now as f64 / old as f64 - now as f64 / rate as f64;
    game.set("clock_shift", &shift.to_variant());
    Change {
        now: if player_tick >= 0 { player_tick } else { now },
        ..change
    }
    .arms(game);
    change.players(game);
    change.round(game);
    change.combat(game);
    change.spawns(game);
    change.objectives(game);
    change.effects(game);
    change.drops(game);
    change.map(game);
    change.setup(game);
    change.recorders(game);
    if let Some(bridge) = minds {
        change.minds(&bridge);
    }
}
