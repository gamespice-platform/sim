//! What the bots' world does once a tick (fc_bots.gd, fc_bots_world.gd): the think rate and knobs, the contacts, the
//! objective and the think tiers. A world of another class is asked for its own `refresh`, `now` and `personas_for`.

use std::cell::Cell;
mod points;

use godot::prelude::*;

use super::bot_build::Rows;
use super::bot_commands::count;
use super::bots::{GSSimFcBotTick, at, size};
use super::{as_object, bot_world, float, int, path, vec3, who};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

/// The tick, game and world of the last tick begun. The world by id: held, it would outlive its game.
pub(super) type Begun = Cell<Option<(i64, InstanceId, InstanceId)>>;

/// GSObjectiveFlag.State.CARRIED.
const CARRIED: i64 = 1;

static CTF: Stock = Stock::new("gs_objective_ctf.gd", &[]);
static SETTINGS: Stock = Stock::new("gs_bot_settings.gd", &[]);

names!(Names {
    aim,
    applies,
    begin,
    brains,
    by_id = "_by_id",
    capture_area_for,
    carrier,
    centre,
    clear,
    clear_flags,
    clock_shift,
    contacts = "_contacts",
    contacts_version,
    ctf,
    every = "_every",
    flags,
    front_of,
    game,
    hill,
    home_team,
    id,
    instantiate = "new",
    keys,
    layout,
    manager,
    mode,
    muster,
    musters = "_musters",
    native_contacts = "_native_contacts",
    now,
    objective,
    objectives,
    of,
    pair_sight,
    personas = "_personas",
    personas_for,
    personas_mode,
    personas_text = "_personas_text",
    plan_base,
    plan_epoch,
    plan_gen,
    plan_gens = "_plan_gens",
    players_by_id = "_players",
    position,
    rated = "_rated",
    refresh,
    scan_budget,
    scan_every,
    set_flag,
    settings_meta = "gs_bot_settings",
    sight = "_sight",
    sight_far,
    sight_far_reuse,
    sight_grid,
    state,
    think_every,
    tick = "_tick",
    tick_rate,
    tier_at,
    tier_eyes,
    tier_ids,
    tier_looks,
    tier_on = "_tier_on",
    tiers,
    update,
    world_for,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// Empties the array or dictionary in property `name` in place.
fn empty(of: &Gd<Object>, name: &StringName, k: &Names) {
    of.get(name).call(&k.clear, &[]);
}

/// Whether the game's mode has sides.
fn team_mode(game: &Gd<Object>, k: &Names) -> bool {
    held::<Object>(game, &k.mode).is_some_and(|mode| who::team_mode(&mode))
}

#[godot_api(secondary)]
impl GSSimFcBotTick {
    /// FcBots.World.refresh: the contacts, objective and tiers of `tick`, once.
    #[func]
    fn refresh_world(&self, mut world: Gd<Object>, tick: i64, rate: f64) {
        crate::calls::hit("GSSimFcBotTick.refresh_world");
        NAMES.with(|k| self.refresh_stock(k, &mut world, tick, rate));
    }

    /// FcBots.World.now: the seconds of the world's tick.
    #[func]
    fn now_of(&self, world: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimFcBotTick.now_of");
        NAMES.with(|k| stock_now(k, &world))
    }

    /// FcBots.settings_base: the game's settings for `world`'s brains; another base starts a new plan generation.
    #[func]
    fn settings_base(&self, mut world: Gd<Object>, game: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcBotTick.settings_base");
        self.base_of(&mut world, &game)
    }
}

/// `world._tick` in seconds.
fn stock_now(k: &Names, world: &Gd<Object>) -> f64 {
    read::<i64>(world, &k.tick).max(0) as f64 / float(&world.get(&k.tick_rate))
        + float(&world.get(&k.clock_shift))
}

impl GSSimFcBotTick {
    /// Whether `world` is FcBots.World itself, not a class that extends it.
    fn stock_world(&self, world: &Gd<Object>) -> bool {
        world
            .get_script()
            .is_some_and(|script| script.instance_id() == self.script("world").instance_id())
    }

    /// The game's world, the think rate and the world's knobs, set once a tick; a tick below 0 or another game sets
    /// them again.
    pub(super) fn tick_world(&self, game: &Gd<Object>, tick: i64) -> Option<Gd<Object>> {
        if tick >= 0
            && let Some((begun, of, world)) = self.begun.get()
            && begun == tick
            && of == game.instance_id()
            && let Ok(world) = Gd::<Object>::try_from_instance_id(world)
        {
            return Some(world);
        }
        NAMES.with(|k| {
            let mut bots = self.script("bots");
            let mut game = game.clone();
            let mut world =
                super::world_of(&game, || bots.call(&k.world_for, &[game.to_variant()]))?;
            let players = size(&who::ids(&mut game));
            let every = match read::<i64>(&bots, &k.think_every) {
                every if every > 0 => every,
                _ if players > int(&self.constant("stagger_above")) => 2,
                _ => 1,
            };
            write(&mut bots, &k.every, every);
            let tiers = bots.get(&k.tiers);
            let on = as_object(&tiers).is_some_and(|mut tiers| applies(&mut tiers, players));
            write(&mut bots, &k.tier_on, on);
            let budget = read::<i64>(&bots, &k.scan_budget);
            let scan = if budget <= 0 || players <= budget {
                1
            } else {
                (players as f64 / budget as f64).ceil() as i64
            };
            write(&mut world, &k.scan_every, scan);
            for knob in [
                &k.sight_far,
                &k.sight_far_reuse,
                &k.pair_sight,
                &k.sight_grid,
            ] {
                world.set(knob, &bots.get(knob));
            }
            world.set(&k.tiers, &tiers);
            self.begun
                .set(Some((tick, game.instance_id(), world.instance_id())));
            Some(world)
        })
    }

    /// [method refresh_world], or the world's own.
    pub(super) fn refresh(&self, world: &mut Gd<Object>, tick: i64, rate: f64) {
        NAMES.with(|k| {
            if self.stock_world(world) {
                self.refresh_stock(k, world, tick, rate);
            } else {
                world.call(&k.refresh, &[tick.to_variant(), rate.to_variant()]);
            }
        });
    }

    /// [method now_of], or the world's own.
    pub(super) fn world_now(&self, world: &Gd<Object>) -> f64 {
        NAMES.with(|k| {
            if self.stock_world(world) {
                stock_now(k, world)
            } else {
                float(&world.clone().call(&k.now, &[]))
            }
        })
    }

    /// The world's `personas_for` for the mode in force, asked only when there is something to load or deal anew.
    pub(super) fn personas(&self, world: &mut Gd<Object>) {
        NAMES.with(|k| {
            let mode = self.script("bots").get(&k.personas_mode);
            if self.stock_world(world)
                && mode == world.get(&k.personas_text)
                && (held::<Object>(world, &k.personas).is_some()
                    || mode == self.constant("personas_off"))
            {
                return;
            }
            world.call(&k.personas_for, &[mode]);
        });
    }

    pub(super) fn base_of(&self, world: &mut Gd<Object>, game: &Gd<Object>) -> Option<Gd<Object>> {
        NAMES.with(|k| {
            // `GSBotSettings.of`: asked only to make the settings of a game that has none yet.
            let kept = game
                .has_meta(&k.settings_meta)
                .then(|| as_object(&game.get_meta(&k.settings_meta)))
                .flatten()
                .filter(|kept| SETTINGS.extends(kept));
            let base = kept
                .or_else(|| as_object(&self.script("settings").call(&k.of, &[game.to_variant()])));
            if base != held::<Object>(world, &k.plan_base) {
                write(world, &k.plan_base, base.clone());
                let mut bots = self.script("bots");
                let gens = read::<i64>(&bots, &k.plan_gens) + 1;
                write(&mut bots, &k.plan_gens, gens);
                write(world, &k.plan_gen, gens);
            }
            base
        })
    }

    fn refresh_stock(&self, k: &Names, world: &mut Gd<Object>, tick: i64, rate: f64) {
        write(world, &k.tick_rate, rate.max(1.0));
        if tick == read::<i64>(world, &k.tick) {
            return;
        }
        write(world, &k.tick, tick);
        let Some(mut game) = held::<Object>(world, &k.game) else {
            return;
        };
        let shift = game
            .get(&k.clock_shift)
            .try_to_relaxed::<f64>()
            .unwrap_or(0.0);
        write(world, &k.clock_shift, shift);
        #[cfg(all(feature = "brain", feature = "pvs"))]
        if let Some(sight) = held::<super::bot_sight::GSSimFcSight>(world, &k.sight) {
            sight.bind().begin(world.clone(), Some(game.clone()));
        }
        write(world, &k.contacts_version, tick);
        empty(world, &k.rated, k);
        let lap = self.lap_start();
        let teams = team_mode(&game, k);
        let eye = who::eye_height();
        let aim = float(&self.constant("chest")) * who::body()[1] / 1.8;
        let players = who::players(&mut game);
        let contacts = held::<Object>(world, &k.native_contacts);
        let rows = contacts.clone().and_then(|contacts| {
            self.build_contacts(world, contacts, &players, tick, (eye, aim), teams)
        });
        if rows.is_none() {
            empty(world, &k.contacts, k);
            empty(world, &k.players_by_id, k);
            world.set("contact_table", &Variant::nil());
        }
        #[cfg(feature = "brain")]
        crate::gs_bot::drop_table::prepare(world);
        self.keep_seen(k, world);
        let hand = self.lap_start();
        let rows = rows.unwrap_or_else(no_rows);
        world.set("_handed_version", &tick.to_variant());
        for (key, value) in [
            "_handed_sensed",
            "_handed_ids",
            "_handed_points",
            "_handed_teams",
            "_handed_alive",
            "_handed_eyes",
            "_handed_positions",
        ]
        .into_iter()
        .zip(rows)
        {
            world.set(key, &value);
        }
        self.lap("br_hand", hand);
        let since = self.lap_start();
        self.refresh_objective(k, world, &game, teams, tick);
        self.lap("brc_objective", since);
        let lap = self.lap("br_contacts", lap);
        if let Some(tiers) = held::<Object>(world, &k.tiers) {
            self.begin_tiers(k, world, contacts, tiers, tick);
        }
        self.lap("br_tiers", lap);
    }

    /// Someone left: only this tick's players have a contact.
    fn keep_seen(&self, k: &Names, world: &Gd<Object>) {
        let (by_id, contacts) = (world.get(&k.by_id), world.get(&k.contacts));
        if size(&by_id) == size(&contacts) {
            return;
        }
        by_id.call(&k.clear, &[]);
        for i in 0..size(&contacts) {
            let contact = at(&contacts, i);
            if let Some(of) = as_object(&contact) {
                by_id.call("set", &[of.get(&k.id), contact]);
            }
        }
    }

    /// The flags as the HUD shows them, or the hill, into GSBotWorld.objective, for the bots' team jobs. Outside those
    /// modes it is empty and every bot roams as in a free-for-all.
    fn refresh_objective(
        &self,
        k: &Names,
        world: &mut Gd<Object>,
        game: &Gd<Object>,
        teams: bool,
        tick: i64,
    ) {
        let objectives = if teams {
            held::<Object>(game, &k.objectives)
        } else {
            None
        };
        let ctf = objectives
            .as_ref()
            .and_then(|o| held::<Object>(o, &k.ctf))
            .filter(|ctf| CTF.extends(ctf));
        let Some(mut ctf) = ctf else {
            let hill = objectives.and_then(|o| self.hill_of(k, &o));
            let area = hill.as_ref().and_then(|hill| path(hill, &["def", "area"]));
            if let (Some(hill), Some(_)) = (hill, area) {
                if let Some(mut objective) = self.objective_of(k, world) {
                    points::aim(&mut objective, game, &hill);
                }
            } else if let Some(mut objective) = held::<Object>(world, &k.objective) {
                #[cfg(feature = "brain")]
                crate::gs_bot::muster::clear(&mut objective);
                #[cfg(not(feature = "brain"))]
                objective.call(&k.clear_flags, &[]);
            }
            return;
        };
        let Some(mut objective) = self.objective_of(k, world) else {
            return;
        };
        let flags = points::flags(&mut ctf);
        let all: Vec<(Gd<Object>, i64)> = (0..size(&flags))
            .filter_map(|i| as_object(&at(&flags, i)))
            .map(|mut flag| {
                let team = points::home(&mut flag);
                (flag, team)
            })
            .collect();
        for (flag, team) in &all {
            let Some(area) = path(flag, &["def", "area"]) else {
                continue;
            };
            let capture = all
                .iter()
                .find(|(other, side)| other != flag && side != team)
                .and_then(|(other, _)| points::capture(other, flag, *team, &flags))
                .map_or(Vector3::INF, |area| vec3(&area.get(&k.centre)));
            let state = int(&flag.get(&k.state));
            let name = flag.get(&k.carrier);
            let carrier = if state == CARRIED && name.call("is_valid_int", &[]).booleanize() {
                int(&name.call("to_int", &[]))
            } else {
                -1
            };
            #[cfg(feature = "brain")]
            crate::gs_bot::muster::flag(
                &mut objective,
                *team,
                vec3(&area.get(&k.centre)),
                vec3(&points::position(flag)),
                carrier,
                state,
                capture,
            );
            #[cfg(not(feature = "brain"))]
            objective.call(
                &k.set_flag,
                &[
                    team.to_variant(),
                    area.get(&k.centre),
                    points::position(flag),
                    carrier.to_variant(),
                    state.to_variant(),
                    capture.to_variant(),
                ],
            );
        }
        // Attackers on a long route gather first (GSBotMuster), on a host that has it.
        if read::<bool>(world, &k.musters)
            && let Some(mut muster) = held::<Object>(&objective, &k.muster)
        {
            let now =
                tick as f64 / float(&world.get(&k.tick_rate)) + float(&world.get(&k.clock_shift));
            #[cfg(feature = "brain")]
            crate::gs_bot::muster::publish(&mut muster, &objective, world.get(&k.contacts), now);
            #[cfg(not(feature = "brain"))]
            muster.call(
                &k.update,
                &[
                    objective.to_variant(),
                    world.get(&k.contacts),
                    now.to_variant(),
                ],
            );
        }
    }

    /// The world's objective, made at its first need; a new one starts the setup plan over.
    fn objective_of(&self, k: &Names, world: &mut Gd<Object>) -> Option<Gd<Object>> {
        if let Some(objective) = held::<Object>(world, &k.objective) {
            return Some(objective);
        }
        let made = self.script("objective").call(&k.instantiate, &[]);
        world.set(&k.objective, &made);
        let epoch = read::<i64>(world, &k.plan_epoch) + 1;
        write(world, &k.plan_epoch, epoch);
        as_object(&made)
    }

    /// The control point at the front, or the hill of a hill mode.
    fn hill_of(&self, _k: &Names, objectives: &Gd<Object>) -> Option<Gd<Object>> {
        points::hill(objectives)
    }

    /// Hands the tiers the live people's eyes and views and the bots' positions (a person is a contact with no brain),
    /// or empty lists when the tiers do not apply at this many contacts.
    fn begin_tiers(
        &self,
        k: &Names,
        world: &Gd<Object>,
        contacts: Option<Gd<Object>>,
        mut tiers: Gd<Object>,
        tick: i64,
    ) {
        let mut script = self.script("contacts");
        let applies = bot_world::table(world).is_some_and(|mut table| {
            let rows = table
                .get("ids")
                .try_to::<PackedInt64Array>()
                .map_or(0, |ids| ids.len() as i64)
                .to_variant();
            applies(&mut tiers, int(&rows))
        });
        let got = if applies {
            contacts
                .and_then(|of| self.tier_rows(&of, &world.get(&k.brains).call(&k.keys, &[]), tick))
        } else {
            None
        };
        if got.is_some() {
            count(&mut script, "tiers_read", 1);
        }
        let got = got.unwrap_or_else(|| {
            [
                PackedVector3Array::new().to_variant(),
                PackedVector3Array::new().to_variant(),
                PackedInt32Array::new().to_variant(),
                PackedVector3Array::new().to_variant(),
            ]
        });
        for (name, rows) in [&k.tier_eyes, &k.tier_looks, &k.tier_ids, &k.tier_at]
            .into_iter()
            .zip(&got)
        {
            script.set(name, rows);
        }
        let players = size(&world.get(&k.contacts));
        #[cfg(feature = "bots")]
        if TIER.extends(&tiers) && TIER.own(&tiers) & 2 == 0 {
            crate::tier::begin_stock(
                &mut tiers,
                players,
                got[0].to(),
                got[1].to(),
                got[2].to(),
                got[3].to(),
            );
            return;
        }
        let mut handed = vec![players.to_variant()];
        handed.extend(got);
        tiers.call(&k.begin, &handed);
    }
}

/// GSBotWorld.set_rows' columns for nobody.
fn no_rows() -> Rows {
    [
        VarArray::new().to_variant(),
        PackedInt64Array::new().to_variant(),
        PackedVector3Array::new().to_variant(),
        PackedInt32Array::new().to_variant(),
        PackedByteArray::new().to_variant(),
        PackedVector3Array::new().to_variant(),
        PackedVector3Array::new().to_variant(),
    ]
}

static TIER: Stock = Stock::new("gs_bot_think_tier.gd", &["applies", "begin"]);
fn applies(tiers: &mut Gd<Object>, players: i64) -> bool {
    if !TIER.extends(tiers) || TIER.own(tiers) & 1 != 0 {
        return tiers.call("applies", vslice![players]).booleanize();
    }
    let above = int(&tiers.get("above"));
    above >= 0
        && players > above
        && int(&tiers.get("near_every")).max(int(&tiers.get("far_every"))) > 1
}
