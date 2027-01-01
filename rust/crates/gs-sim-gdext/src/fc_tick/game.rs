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

fn press(jail: &mut Gd<Object>, tick: i64) -> bool {
    static BUTTON: Stock = Stock::new("fc_jail.gd", &["press", "can_press"]);
    if !BUTTON.extends(jail) || BUTTON.own(jail) != 0 {
        return jail.call("press", &[tick.to_variant()]).booleanize();
    }
    let opened = int(&jail.get("opened_at"));
    if !jail.get("enabled").booleanize()
        || (opened >= 0
            && tick < opened + int(&jail.get("open_ticks")) + int(&jail.get("cooldown_ticks")))
    {
        return false;
    }
    jail.set("opened_at", &tick.to_variant());
    true
}

/// Fatal Contact's game tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickGame {}

#[godot_api]
impl GSSimFcTickGame {
    #[func]
    fn player_spawned(&self, mut player: Gd<Object>, mut stack: Gd<Object>) {
        super::class_spawn::spawned(&mut stack, &mut player);
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn give_bot_loadout(mut game: Gd<Object>, mut player: Gd<Object>) -> bool {
        super::kit::bot(&mut game, &mut player)
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn give_loadout(mut player: Gd<Object>, entries: AnyArray) {
        super::kit::give(&mut player, entries);
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn give_default_loadout(mut player: Gd<Object>) {
        super::kit::give_default(&mut player);
    }

    /// The next life's kit for bot `id` from a pool of `fc_bot_loadouts.gd`; null when nothing can be drawn.
    #[cfg(feature = "weapon")]
    #[func]
    fn draw_bot_kit(mut kits: Gd<Object>, id: i64, difficulty: GString) -> Option<Gd<Object>> {
        super::kit::draw_kit(&mut kits, id, &difficulty)
    }

    /// `[loadout, entries]` of a kit, memoed in the pool.
    #[cfg(feature = "weapon")]
    #[func]
    fn bot_kit_built(
        mut kits: Gd<Object>,
        kit: Gd<Object>,
        mut manager: Gd<Object>,
        key: GString,
    ) -> VarArray {
        super::kit::built_for(&mut kits, &kit, &mut manager, &key)
    }

    /// `GSLoadoutManager.resolve`'s entries in the order they are given, stably.
    #[cfg(feature = "weapon")]
    #[func]
    fn in_give_order(entries: AnyArray) -> Array<VarDictionary> {
        super::kit::give_order(&entries)
    }

    /// Moves every tick-counted value of a running game to a new tick rate, in place.
    #[func]
    fn rescale_ticks(
        mut game: Gd<Object>,
        old: i64,
        rate: i64,
        minds: Option<Gd<Object>>,
        player_tick: i64,
    ) {
        super::tick_rescale::apply(&mut game, old, rate, minds, player_tick);
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn hold_slot(mut player: Gd<Object>, slot: i64) {
        super::kit::hold_stock(&mut player, slot);
    }

    #[func]
    fn spawn_player(mut player: Gd<Object>, at: Transform3D, tick: i64, protection: i64) {
        super::respawn::spawn(&mut player, at, tick, protection);
    }

    #[func]
    fn respawn_due(mut game: Gd<Object>, key: GString, point: Option<Gd<Object>>, tick: i64) {
        super::respawn::due_stock(&mut game, key, point, tick);
    }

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
            if area.contains_point(vec3(&state.get("position"))) && press(&mut jail, tick) {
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
        let held = game.get("_round_frozen_ids").to::<Dictionary<i64, bool>>();
        if !want && held.is_empty() {
            return;
        }
        let Some(mut table) = as_object(&super::table(&game)) else {
            return;
        };
        let ids: PackedInt64Array = held.keys_array().iter_shared().collect();
        #[cfg(all(feature = "players", feature = "events"))]
        let moves = if let Ok(native) = table
            .clone()
            .try_cast::<crate::player_state::GSSimPlayerState>()
        {
            native.bind().hold_moves(ids, want)
        } else {
            table.call("hold_moves", vslice![ids, want]).to()
        };

        #[cfg(not(all(feature = "players", feature = "events")))]
        let moves = table
            .call("hold_moves", vslice![ids, want])
            .to::<PackedInt64Array>();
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

    /// Pulse damage and lockers share the same resident player table. A player moved after the table was written
    /// is checked at its current position before any waits are started.
    #[func]
    pub(super) fn hurt(&self, game: Gd<Object>, pulses: Gd<Object>, volumes: Variant, noclip: i64) {
        pulse(game, pulses, volumes, noclip, true);
    }

    #[func]
    pub(super) fn regen(
        &self,
        game: Gd<Object>,
        pulses: Gd<Object>,
        volumes: Variant,
        noclip: i64,
    ) {
        pulse(game, pulses, volumes, noclip, false);
    }

    /// Respawns that fell due while the match warms up.
    #[func]
    pub(super) fn respawn_in_warmup(&self, mut game: Gd<Object>, warmup: i64) {
        crate::calls::hit("GSSimFcTickGame.respawn_in_warmup");
        let Some(match_node) = object(&game, "match_node") else {
            return;
        };
        if int(&match_node.get("state")) != warmup {
            return;
        }
        let tick = int(&game.get("_tick"));
        for key in crate::match_tick::spawn::ready(&match_node, tick) {
            if crate::match_tick::spawn::active(&match_node, &key) {
                let spawn = crate::match_tick::spawn::choose(
                    &match_node,
                    &key,
                    tick,
                    StringName::default(),
                );
                super::respawn::due(&mut game, key, spawn, tick);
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
        let mut at = game.get("_roster_at").to::<Dictionary<i64, i64>>();
        let players = game.get("_players").to::<godot::builtin::AnyDictionary>();
        roster.call("clear", &[]);
        at.clear();
        let mut ids: Vec<i64> = players
            .keys_array()
            .iter_shared()
            .map(|key| int(&key))
            .collect();
        ids.sort_unstable();
        let mut packed = PackedInt64Array::new();
        for (row, &id) in ids.iter().enumerate() {
            packed.push(id);
            at.set(id, row as i64);
            roster.call("append", vslice![players.get(id).unwrap_or_default()]);
        }
        game.set("_roster_ids", &packed.to_variant());
        game.set("_roster_dirty", &false.to_variant());
        let generation = int(&game.get("_roster_gen"));
        game.set("_roster_gen", &(generation + 1).to_variant());
        hull_grid.set("live", &false.to_variant());
    }
}

fn pulse(mut game: Gd<Object>, pulses: Gd<Object>, volumes: Variant, noclip: i64, hurts: bool) {
    let tick = int(&game.get("_tick"));
    let Some(mut native) = object(&pulses, "_native")
        .and_then(|p| p.try_cast::<crate::map_pulses::GSSimMapPulses>().ok())
    else {
        return;
    };
    let (Ok(table), Ok(volumes)) = (
        super::table(&game).try_to(),
        volumes.try_to::<Array<VarDictionary>>(),
    ) else {
        return;
    };
    let [radius, stand, crouch] = super::who::body();
    let seconds = float(&pulses.get("_seconds"));
    let below =
        object(&pulses, "FcMapMechanics").map_or(0.0, |rules| float(&rules.get("TOUCH_BELOW")));
    let due = {
        let mut rows = native.bind_mut();
        rows.prepare(
            volumes.clone(),
            tick,
            int(&game.get("tick_rate")),
            Vector3::new(radius as f32, stand as f32, crouch as f32),
            below,
            seconds,
            pulses.get("_shared").booleanize(),
        );
        rows.pulses(table, tick)
    };
    let players = game.get("_players");
    for pair in due.as_slice().as_chunks::<2>().0 {
        let (id, volume) = (pair[0], pair[1]);
        let Some(mut who) = player(&players, id) else {
            continue;
        };
        if !alive(&who) {
            continue;
        }
        let at = if volume < 0 {
            let Some(state) = path(&who, &["controller", "state"]) else {
                continue;
            };
            if int(&state.get("mode")) == noclip {
                continue;
            }
            let team = super::who::side(&mut game, id);
            native.bind_mut().pulse_at(
                id,
                team,
                vec3(&state.get("position")),
                float(&state.get("crouch_fraction")),
                tick,
            )
        } else {
            PackedInt64Array::from(&[volume][..])
        };
        if at.is_empty() {
            continue;
        }
        if hurts {
            for &index in at.as_slice() {
                if let Some(row) = volumes.get(index as usize) {
                    hurt_pulse(&mut game, &who, index, &row, seconds, tick);
                }
            }
        } else {
            if let Some(mut health) = object(&who, "health") {
                let most = float(&health.get("max_health"));
                crate::gs_combat::healths::heal(&mut health, most, 0);
            }
            refill(&mut who, 1.0);
        }
    }
}

fn hurt_pulse(
    game: &mut Gd<Object>,
    who: &Gd<Object>,
    index: i64,
    row: &VarDictionary,
    seconds: f64,
    tick: i64,
) {
    static GAME: Stock = Stock::new("fc_game_tick.gd", &["_hurt_pulse"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        game.call("_hurt_pulse", &[who.to_variant(), index.to_variant()]);
        return;
    }
    let amount = row.get("damage").map_or(0.0, |v| float(&v)) * seconds;
    let Some(mut health) = object(who, "health").filter(|h| h.get("alive").booleanize()) else {
        return;
    };
    if amount < 0.0 {
        crate::gs_combat::healths::heal(&mut health, -amount, 0);
    } else if amount > 0.0
        && let Some(mut combat) = object(game, "combat")
    {
        crate::gs_combat::direct::world(&mut combat, int(&who.get("player_id")), amount, tick);
    }
}

pub(super) fn refill(who: &mut Gd<Object>, share: f64) {
    static PLAYER: Stock = Stock::new("fc_player_ammo.gd", &["refill_ammo"]);
    static DEF: Stock = Stock::new("gs_weapon_def.gd", &["uses_ammo", "reserve_cap"]);
    if !PLAYER.extends(who) || PLAYER.own(who) != 0 {
        who.call("refill_ammo", &[share.to_variant()]);
        return;
    }
    let Some(mut arsenal) = object(who, "arsenal") else {
        return;
    };
    crate::gs_weapon::carry::visit(&arsenal.clone(), |_, slot| {
        let Some(mut def) = object(&slot, "def") else {
            return;
        };
        let kind = def
            .get("ammo_type")
            .try_to_relaxed::<StringName>()
            .unwrap_or_default();
        if kind.is_empty() || def.get("infinite_reserve").booleanize() {
            return;
        }
        let hooks = DEF.own(&def);
        let uses = if hooks & 1 != 0 || !DEF.extends(&def) {
            def.call("uses_ammo", &[]).booleanize()
        } else {
            int(&def.get("cost_per_use")) > 0
        };
        if !uses {
            return;
        }
        let cap = if hooks & 2 != 0 || !DEF.extends(&def) {
            int(&def.call("reserve_cap", &[]))
        } else {
            let max = int(&def.get("reserve_max"));
            if max > 0 {
                max
            } else {
                int(&def.get("reserve"))
            }
        };
        crate::gs_weapon::carry::add_ammo(&mut arsenal, &kind, (cap as f64 * share).ceil() as i64);
    });
}
