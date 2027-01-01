//! `GSSimHideRound`: the loops over everybody in Hide & Seek's tick (`HsGame._step`), gathered,
//! worked out and written back in one call each. What happens *because* of one (a catch, a use, a
//! fall, a taunt) is the game's own event, made in script on the tick it happens.

use crate::catching::GSSimCatching;
use crate::deathrun_port::{Names, Obj, side_of};
use crate::names::{held, names, read, write};
use crate::player_rows::GSSimPlayerRows;
use crate::roster_tick::GROUND;
use crate::traps::v3;
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::classes::Script;
use godot::classes::{Node, Node3D};
use godot::prelude::*;
use gs_sim_math::Vec3;

use super::{HIDERS, SEEKERS};

#[path = "round_steps.rs"]
mod round_steps;

/// What a seeker is asked for, in `catching`'s flags.
const TOUCH: i64 = 1;
const SIGHT: i64 = 2;
/// A game's own `_toucher` / `_watcher` answers instead of the library.
const OWN_TOUCHER: i64 = 4;
const OWN_WATCHER: i64 = 8;
/// In the judged answers: this hider was not asked about.
const NOT_JUDGED: i32 = -2;
/// How near a launcher's middle a throw is possible (gs-props' `launch_for`), squared.
const LAUNCH_NEAR_SQ: f32 = 9.0;
/// A command that named no view: `[lag_q, tick, back, span]`.
const NO_VIEW: [i64; 4] = [-1, 0, 0, 0];

names!(Keys {
    held_until,
    use_was_held,
    caught,
    watched_by,
    sight_meter,
    taunt_meter,
    marked,
    flashlight_ready,
    sampler,
    script,
    phase,
    _decided,
    // Methods of the game, the controller, the taunts and the toys.
    _on_caught_by,
    _judged_hiders,
    _judged_hunting,
    _judged_now,
    _toucher,
    _watcher,
    assign,
    before_tick,
    observe,
    meter,
    due,
    launch_for,
    hull_height,
    // GSPropTaunts, its state and the toy box.
    _state,
    auto_after,
    auto_radius,
    cooldown,
    rules,
    head_tolerance,
    find,
    enabled,
    toys,
    _launchers,
    _launchers_of,
    _unthrown_tick,
    mode,
    position,
    velocity,
    radius,
    stand_height,
    // A player behaviour's last named view.
    last_view_q,
    last_view_tick,
    last_view_back,
    last_view_span,
});

/// The loops of a round's tick; holds no state of its own.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHideRound {
    keys: Keys,
    #[init(val = Names::new())]
    names: Names,
}

#[godot_api]
impl GSSimHideRound {
    /// Lets go of everybody whose hold has run out at `now`; a seeker still `counting` keeps the
    /// `hold` modifier.
    #[func]
    pub(crate) fn holds(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        now: f64,
        counting: bool,
        hold: StringName,
    ) {
        crate::calls::hit("GSSimHideRound.holds");
        for (id, mut player) in people(&players) {
            let until: f64 = read(&player, &self.keys.held_until);
            if until < 0.0 || now < until {
                continue;
            }
            write(&mut player, &self.keys.held_until, -1.0_f64);
            if counting && side_of(&sides, &id) == SEEKERS {
                continue;
            }
            if let Some(mut controller) = held::<Object>(&player, &self.names.controller) {
                crate::movement_modifiers::change(&mut controller, &hold, false);
            }
        }
    }

    /// Everybody's use key made an edge; the ids whose press counts: up, in the round, not held still.
    #[func]
    pub(crate) fn presses(&self, players: AnyDictionary, hold: StringName) -> VarArray {
        crate::calls::hit("GSSimHideRound.presses");
        let mut pressed = VarArray::new();
        for (id, mut player) in people(&players) {
            let wants: bool = read(&player, &self.names.wants_use);
            let was: bool = read(&player, &self.keys.use_was_held);
            if wants != was {
                write(&mut player, &self.keys.use_was_held, wants);
            }
            if !wants || was || !self.names.plays(&player) {
                continue;
            }
            let free = held::<Object>(&player, &self.names.controller)
                .is_some_and(|mut c| !crate::movement_modifiers::has(&mut c, &hold));
            if free {
                pressed.push(&id);
            }
        }
        pressed
    }

    /// Who is caught this tick. `rows` gathers, `table` (its sights and rules set) judges, both may
    /// be null; the meters and `watched_by` are written here, `fill` and `drain` being a tick's
    /// share. A hider caught goes to `game._on_caught_by(id, by, sight)` at once, and the walk ends
    /// when that decides the round. `loading` may be unset.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn catching(
        &self,
        game: Gd<Object>,
        rows: Option<Gd<GSSimPlayerRows>>,
        table: Option<Gd<GSSimCatching>>,
        players: AnyDictionary,
        sides: AnyDictionary,
        stock: Option<Gd<Script>>,
        loading: Callable,
        flags: i64,
        fill: f64,
        drain: f64,
    ) {
        crate::calls::hit("GSSimHideRound.catching");
        let k = &self.keys;
        let mut game = game;
        let is_loading = |id: &Variant| crate::port_gs_game::loading::is_loading(&loading, id);

        let mut hunting = VarArray::new();
        let mut hunters: Vec<Variant> = Vec::new();
        let mut hiding = VarArray::new();
        let mut hiders: Vec<(Variant, Obj)> = Vec::new();
        for (id, player) in people(&players) {
            match side_of(&sides, &id) {
                SEEKERS => {
                    if self.names.plays(&player)
                        && read::<f64>(&player, &k.held_until) < 0.0
                        && !is_loading(&id)
                    {
                        hunting.push(&player);
                        hunters.push(id);
                    }
                }
                HIDERS => {
                    hiding.push(&player);
                    hiders.push((id, player));
                }
                _ => {}
            }
        }

        let judged = match (&rows, table) {
            (Some(rows), Some(mut table)) if !hiders.is_empty() && !hunters.is_empty() => {
                judge(&rows.bind(), &mut table, &hunting, &hiding, stock)
            }
            _ => Vec::new(),
        };
        // A round with an override of its own finds the tick's answers on the game, for the base to give: two numbers
        // for each hider (who touches, who watches: a place among the hunters).
        let asked_of = game.get(&k._judged_hunting);
        if flags & (OWN_TOUCHER | OWN_WATCHER) != 0 {
            let answers: PackedInt32Array = judged.iter().copied().collect();
            game.get(&k._judged_hiders)
                .call(&k.assign, &[hiding.to_variant()]);
            asked_of.call(&k.assign, &[hunting.to_variant()]);
            write(&mut game, &k._judged_now, answers);
        }

        let phase: i64 = read(&game, &k.phase);
        for (slot, (id, player)) in hiders.iter_mut().enumerate() {
            if read::<i64>(&game, &k.phase) != phase || read::<bool>(&game, &k._decided) {
                return;
            }
            if read::<bool>(player, &k.caught) || !self.names.plays(player) {
                continue;
            }
            // Behind its cover a client cannot see or run: no touch, no sight, and the meter rests.
            if is_loading(id) {
                write(player, &k.watched_by, StringName::default());
                continue;
            }
            let body = player.to_variant();
            let mut asked = |own: i64, sight: usize| -> Option<Variant> {
                let place = if flags & own != 0 {
                    let hook = if sight == 1 { &k._watcher } else { &k._toucher };
                    let who = game.call(hook, &[body.clone(), asked_of.clone()]);
                    hunting
                        .iter_shared()
                        .position(|hunter| hunter == who)
                        .map_or(-1, |at| at as i64)
                } else {
                    i64::from(judged.get(slot * 2 + sight).copied().unwrap_or(NOT_JUDGED))
                };
                hunters.get(usize::try_from(place).ok()?).cloned()
            };
            let toucher = if flags & TOUCH != 0 {
                asked(OWN_TOUCHER, 0)
            } else {
                None
            };
            if let Some(by) = toucher {
                game.call(&k._on_caught_by, &[id.clone(), by, false.to_variant()]);
                continue;
            }
            if flags & SIGHT == 0 {
                continue;
            }
            let watcher = asked(OWN_WATCHER, 1);
            let was: f64 = read(player, &k.sight_meter);
            let meter = match &watcher {
                Some(by) => {
                    player.set(&k.watched_by, by);
                    (was + fill).min(1.0)
                }
                None => (was - drain).max(0.0),
            };
            if meter != was {
                write(player, &k.sight_meter, meter);
            }
            if meter >= 1.0 {
                let by = player.get(&k.watched_by);
                game.call(&k._on_caught_by, &[id.clone(), by, true.to_variant()]);
            }
        }
    }

    /// Where every hider stands, noted on `taunts` (a `GSPropTaunts`) at `now`, and their meters
    /// (0 unless `shown`). Answers the ids of those made to taunt. A script of the game's own
    /// (`stock` false) is asked through its methods.
    #[func]
    pub(crate) fn taunts(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        taunts: Gd<Object>,
        now: f64,
        shown: bool,
        stock: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimHideRound.taunts");
        let k = &self.keys;
        let mut taunts = taunts;
        let mut due = VarArray::new();
        let mut state: VarDictionary = read(&taunts, &k._state);
        let after: f64 = read(&taunts, &k.auto_after);
        let radius: f64 = read(&taunts, &k.auto_radius);
        let cooldown: f64 = read(&taunts, &k.cooldown);

        for (id, mut player) in people(&players) {
            if side_of(&sides, &id) != HIDERS || !self.names.plays(&player) {
                continue;
            }
            let Some(motor) = self.names.state(&player) else {
                continue;
            };
            let at: Vector3 = read(&motor, &k.position);
            let (meter, made) = if stock {
                watch(&mut state, &id, at, now, after, radius, cooldown)
            } else {
                let clock = now.to_variant();
                taunts.call(&k.observe, &[id.clone(), at.to_variant(), clock.clone()]);
                let meter = taunts.call(&k.meter, &[id.clone(), clock.clone()]);
                let made = taunts.call(&k.due, &[id.clone(), clock]);
                (meter.try_to_relaxed::<f64>().unwrap_or(0.0), truth(&made))
            };
            let meter = if shown { meter } else { 0.0 };
            if read::<f64>(&player, &k.taunt_meter) != meter {
                write(&mut player, &k.taunt_meter, meter);
            }
            if made {
                due.push(&id);
            }
        }
        due
    }

    /// How many of `side` are up and in the round.
    #[func]
    pub(crate) fn left(&self, players: AnyDictionary, sides: AnyDictionary, side: i64) -> i64 {
        crate::calls::hit("GSSimHideRound.left");
        people(&players)
            .filter(|(id, player)| side_of(&sides, id) == side && self.names.plays(player))
            .count() as i64
    }

    /// The hiders still up are given away while `on`.
    #[func]
    pub(crate) fn mark(&self, players: AnyDictionary, sides: AnyDictionary, on: bool) {
        crate::calls::hit("GSSimHideRound.mark");
        for (id, mut player) in people(&players) {
            if side_of(&sides, &id) != HIDERS {
                continue;
            }
            let marked = on && self.names.plays(&player);
            if read::<bool>(&player, &self.keys.marked) != marked {
                write(&mut player, &self.keys.marked, marked);
            }
        }
    }

    /// The ids of everybody in the round below `floor`.
    #[func]
    pub(crate) fn fallen(&self, players: AnyDictionary, floor: f64) -> VarArray {
        crate::calls::hit("GSSimHideRound.fallen");
        let mut down = VarArray::new();
        for (id, player) in people(&players) {
            let below = self.names.state(&player).is_some_and(|motor| {
                f64::from(read::<Vector3>(&motor, &self.keys.position).y) < floor
            });
            if below && self.names.plays(&player) {
                down.push(&id);
            }
        }
        down
    }

    /// The ids of everybody whose light the map has not set yet.
    #[func]
    fn unlit(&self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimHideRound.unlit");
        let mut dark = VarArray::new();
        for (id, player) in people(&players) {
            if !read::<bool>(&player, &self.keys.flashlight_ready) {
                dark.push(&id);
            }
        }
        dark
    }

    /// Everybody's feet, by id.
    #[func]
    pub(crate) fn feet(&self, players: AnyDictionary) -> VarDictionary {
        crate::calls::hit("GSSimHideRound.feet");
        let mut feet = VarDictionary::new();
        for (id, player) in people(&players) {
            if let Some(motor) = self.names.state(&player) {
                feet.set(&id, read::<Vector3>(&motor, &self.keys.position));
            }
        }
        feet
    }

    /// The start of everybody's move, for the players of `ids` in their row order: `[on, falls,
    /// thrown, views]`. `on` is who moves (their command sampled), `falls` id to the speed of
    /// whoever comes down at `fast` or more, `thrown` whether a toy throws anybody, and `views`
    /// four numbers a row from `behaviours` (peer to player behaviour), empty when that is null.
    /// `toys` is the map's toy box or null; with `own_launch` the game's own look at the throw is
    /// asked for everybody on the ground.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn gather(
        &self,
        players: AnyDictionary,
        ids: AnyArray,
        tick: i64,
        delta: f64,
        fast: f64,
        behaviours: Variant,
        toys: Option<Gd<Object>>,
        own_launch: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimHideRound.gather");
        let k = &self.keys;
        let launchers = toys.map(|toys| self.launchers(toys)).unwrap_or_default();
        let behaviours = behaviours.try_to::<AnyDictionary>().ok();
        let mut on = PackedByteArray::new();
        let mut falls = VarDictionary::new();
        let mut thrown = false;
        let mut views = PackedInt64Array::new();

        for id in ids.iter_shared() {
            let player: Option<Obj> = players.get(&id).and_then(|v| v.try_to().ok());
            let moves = player
                .filter(|player| self.names.plays(player))
                .is_some_and(|player| {
                    let Some(motor) = self.names.state(&player) else {
                        return false;
                    };
                    let velocity: Vector3 = read(&motor, &k.velocity);
                    if -f64::from(velocity.y) >= fast {
                        falls.set(&id, f64::from(velocity.y));
                    }
                    if !self.sampled(player.clone(), delta) {
                        return false;
                    }
                    if let Some(mut controller) = held::<Object>(&player, &self.names.controller)
                        && read::<i64>(&motor, &k.mode) == GROUND
                    {
                        let at: Vector3 = read(&motor, &k.position);
                        if own_launch
                            || launchers
                                .iter()
                                .any(|l| l.distance_squared_to(at) <= LAUNCH_NEAR_SQ)
                        {
                            thrown |= crate::walk_hooks::thrown(&mut controller, tick);
                        } else {
                            write(&mut controller, &k._unthrown_tick, tick);
                        }
                    }
                    true
                });
            on.push(u8::from(moves));
            if let Some(behaviours) = &behaviours {
                for n in self.view_of(behaviours, &id) {
                    views.push(n);
                }
            }
        }
        varray![&on, &falls, thrown, &views]
    }

    /// The bodies a faller may land on and, for each faller of `falls`, those near enough:
    /// `[hulls, near]`, the hulls as `GSStomp.find` reads them. `near` is empty unless `paired`.
    #[func]
    fn stomps(
        &self,
        players: AnyDictionary,
        falls: AnyDictionary,
        tolerance: f64,
        paired: bool,
        stock: Option<Gd<Script>>,
    ) -> VarArray {
        crate::calls::hit("GSSimHideRound.stomps");
        let k = &self.keys;
        let mut hulls: Vec<VarDictionary> = Vec::new();
        let mut feet: Vec<Vec3> = Vec::new();
        let mut heights: Vec<f64> = Vec::new();
        let mut fallers: Vec<i32> = Vec::new();
        let mut who: Vec<Variant> = Vec::new();
        let mut widest = 0.0_f64;

        for (id, mut player) in people(&players) {
            if !self.names.plays(&player) {
                continue;
            }
            let Some(controller) = held::<Object>(&player, &self.names.controller) else {
                continue;
            };
            let (Some(motor), Some(tunables)) = (
                held::<Object>(&controller, &self.names.state),
                held::<Object>(&controller, &self.names.tunables),
            ) else {
                continue;
            };
            let at: Vector3 = read(&motor, &k.position);
            let radius: f64 = read(&tunables, &k.radius);
            let own = stock.as_ref().is_some_and(|stock| {
                held::<Script>(&player, &k.script)
                    .is_none_or(|s| s.instance_id() != stock.instance_id())
            });
            let height = if own {
                player
                    .call(&k.hull_height, &[])
                    .try_to_relaxed::<f64>()
                    .unwrap_or(0.0)
            } else {
                read(&tunables, &k.stand_height)
            };
            if falls.contains_key(&id) {
                fallers.push(hulls.len() as i32);
                who.push(id);
            }
            widest = widest.max(radius);
            feet.push(v3(at));
            heights.push(height);
            hulls.push(vdict! {
                "id" => self.names.entity(&player),
                "feet" => at,
                "height" => height,
                "radius" => radius,
                "team" => -1_i64,
            });
        }

        let mut near = VarDictionary::new();
        if paired {
            let pairs =
                gs_sim_crowd::stomp::under(&feet, &heights, &fallers, 2.0 * widest, tolerance);
            let mut at = 0;
            for id in &who {
                let Some(&count) = pairs.get(at) else {
                    break;
                };
                let mut found = VarArray::new();
                for slot in pairs.iter().skip(at + 1).take(count.max(0) as usize) {
                    if let Some(hull) = hulls.get(*slot as usize) {
                        found.push(hull);
                    }
                }
                near.set(id, &found);
                at += 1 + count.max(0) as usize;
            }
        }
        let hulls: VarArray = hulls.iter().map(|hull| hull.to_variant()).collect();
        varray![&hulls, &near]
    }

    /// Who came down on whom this tick, as pairs of the player and the victim's entity: [method stomps], then
    /// `GSStomp.find` for everybody of [param falls] (id to the speed they fell at) still up. With [param paired] false a
    /// game's own `stomp` is given every hull.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn stomp_hits(
        &self,
        players: AnyDictionary,
        falls: AnyDictionary,
        stomp: Gd<Object>,
        paired: bool,
        stock: Option<Gd<Script>>,
        tick: i64,
        tick_rate: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimHideRound.stomp_hits");
        let k = &self.keys;
        let mut stomp = stomp;
        let tolerance = held::<Object>(&stomp, &k.rules)
            .map_or(0.0, |rules| read::<f64>(&rules, &k.head_tolerance));
        let found = self.stomps(players.clone(), falls.clone(), tolerance, paired, stock);
        let hulls = found.at(0);
        let near: VarDictionary = found.at(1).to();
        let mut hits = VarArray::new();
        for (id, speed) in falls.iter_shared() {
            let Some(mut player) = players.get(&id).and_then(|p| p.try_to::<Obj>().ok()) else {
                continue;
            };
            if !super::draw::alive(&mut player) {
                continue;
            }
            let Some(controller) = held::<Object>(&player, &self.names.controller) else {
                continue;
            };
            let (Some(motor), Some(tunables)) = (
                held::<Object>(&controller, &self.names.state),
                held::<Object>(&controller, &self.names.tunables),
            ) else {
                continue;
            };
            let speed = speed.try_to_relaxed::<f64>().unwrap_or(0.0);
            let victim = stomp.call(
                &k.find,
                &[
                    self.names.entity(&player).to_variant(),
                    motor.get(&k.position),
                    tunables.get(&k.radius),
                    (-speed).to_variant(),
                    (-1_i64).to_variant(),
                    near.get(&id).unwrap_or_else(|| hulls.clone()),
                    tick.to_variant(),
                    tick_rate.to_variant(),
                ],
            );
            if victim.try_to::<i64>().is_ok_and(|victim| victim != 0) {
                hits.push(&varray![&player, &victim].to_variant());
            }
        }
        hits
    }

    /// The hunter the tick's answers name for [param hider] (its `_judged_now`): who touches, or with [param sight] who
    /// watches; null for nobody.
    #[func]
    fn judged(
        &self,
        hunting: AnyArray,
        answers: PackedInt32Array,
        hiders: AnyArray,
        hider: Option<Obj>,
        sight: bool,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimHideRound.judged");
        let hider = hider?.to_variant();
        let slot = hiders.iter_shared().position(|who| who == hider)?;
        let found = answers.get(slot * 2 + usize::from(sight))?;
        hunting
            .get(usize::try_from(found).ok()?)?
            .try_to::<Obj>()
            .ok()
    }
}

impl GSSimHideRound {
    /// The first half of a player's tick: false while the load gate holds the body, whose own keys
    /// are read here unless its class has its own `before_tick`.
    fn sampled(&self, player: Obj, delta: f64) -> bool {
        let sampler = player.get(&self.keys.sampler);
        if !sampler.is_nil() {
            let mut player = player;
            #[cfg(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "volumes"
            ))]
            {
                static PLAYER: crate::stock::Stock =
                    crate::stock::Stock::new("hs_player.gd", &["before_tick"]);
                if PLAYER.extends(&player)
                    && PLAYER.own(&player) == 0
                    && let Ok(sampler) = sampler.try_to::<Obj>()
                    && let Some(controller) = held::<Object>(&player, &self.names.controller)
                    && let Ok(node) = player.clone().try_cast::<Node>()
                {
                    let inside = node.is_inside_tree();
                    if inside && !node.can_process() {
                        return false;
                    }
                    // Settling under the cover runs the body with its input off.
                    let command = if inside && gated(&node) {
                        crate::player_controller::drive::new_command()
                    } else {
                        crate::player_controller::sampler::sample_command(sampler, delta)
                    };
                    if let Some(command) = command {
                        crate::controller_turn::give(&controller, &command.to_variant());
                    }
                    return true;
                }
            }
            return truth(&player.call(&self.keys.before_tick, &[delta.to_variant()]));
        }
        player
            .try_cast::<Node>()
            .is_ok_and(|node| !node.is_inside_tree() || node.can_process())
    }

    /// Where the trampolines and pads of a toy box stand; none while its rules are off.
    fn launchers(&self, mut toys: Obj) -> Vec<Vector3> {
        let k = &self.keys;
        if !held::<Object>(&toys, &k.rules).is_some_and(|rules| read(&rules, &k.enabled)) {
            return Vec::new();
        }
        let count = toys
            .get(&k.toys)
            .try_to::<AnyArray>()
            .map_or(0, |all| all.len() as i64);
        if read::<i64>(&toys, &k._launchers_of) != count {
            // Its own look makes the list again; nobody stands down there.
            let nowhere = Vector3::new(0.0, -1.0e9, 0.0);
            toys.call(
                &k.launch_for,
                &[nowhere.to_variant(), Vector3::ZERO.to_variant()],
            );
        }
        let Ok(list) = toys.get(&k._launchers).try_to::<AnyArray>() else {
            return Vec::new();
        };
        list.iter_shared()
            .filter_map(|toy| toy.try_to::<Gd<Node3D>>().ok())
            .map(|toy| toy.get_global_position())
            .collect()
    }

    /// The view a player's last command named; a stand-in has no behaviour, and no view.
    fn view_of(&self, behaviours: &AnyDictionary, id: &Variant) -> [i64; 4] {
        let k = &self.keys;
        let peer = id.to_string();
        let peer = GString::from(peer.strip_prefix('u').unwrap_or(&peer)).to_int();
        let Some(from) = behaviours.get(peer).and_then(|b| b.try_to::<Obj>().ok()) else {
            return NO_VIEW;
        };
        [
            &k.last_view_q,
            &k.last_view_tick,
            &k.last_view_back,
            &k.last_view_span,
        ]
        .map(|name| read(&from, name))
    }
}

/// Everybody of a game's `players`, taken out first: what is called on one may change the table.
fn people(players: &AnyDictionary) -> impl Iterator<Item = (Variant, Obj)> + use<> {
    let all: Vec<(Variant, Obj)> = players
        .iter_shared()
        .filter_map(|(id, player)| Some((id, player.try_to::<Obj>().ok()?)))
        .collect();
    all.into_iter()
}

/// Whether the load gate over `node` is still closed: the nearest an ancestor holds, else the registered one.
#[cfg(feature = "motor")]
fn gated(node: &Gd<Node>) -> bool {
    /// `GSLoadGate.State.OPEN`.
    const OPEN: i64 = 2;
    let meta = StringName::from("gs_load_gate");
    let mut at = Some(node.clone());
    while let Some(here) = at {
        if here.has_meta(&meta)
            && let Ok(gate) = here.get_meta(&meta).try_to::<Obj>()
        {
            return gate.get("_state").try_to::<i64>().is_ok_and(|s| s != OPEN);
        }
        at = here.get_parent();
    }
    crate::gs_net::service("gs_load_gate")
        .filter(|gate| gate.has_method("is_open"))
        .is_some_and(|gate| gate.get("_state").try_to::<i64>().is_ok_and(|s| s != OPEN))
}

fn truth(answer: &Variant) -> bool {
    answer.try_to_relaxed().unwrap_or(false)
}

/// Two numbers for each of `hiding`: who touches, who watches (a place in `hunting`, or below 0).
fn judge(
    rows: &GSSimPlayerRows,
    table: &mut Gd<GSSimCatching>,
    hunting: &VarArray,
    hiding: &VarArray,
    stock: Option<Gd<Script>>,
) -> Vec<i32> {
    let gathered = rows.seek(
        hunting.clone().upcast_any_array(),
        hiding.clone().upcast_any_array(),
        stock,
    );
    let column = |i: usize| -> PackedVector3Array { gathered.at(i).try_to().unwrap_or_default() };
    let slots: PackedInt32Array = gathered.at(3).try_to().unwrap_or_default();
    let mut table = table.bind_mut();
    if slots.is_empty() || !table.set_hunters(column(0), column(1), column(2)) {
        return Vec::new();
    }
    let found = table.judge(column(4), gathered.at(5).try_to().unwrap_or_default());
    if found.len() != slots.len() * 2 {
        return Vec::new();
    }
    let mut judged = vec![NOT_JUDGED; hiding.len() * 2];
    for (slot, pair) in slots
        .as_slice()
        .iter()
        .zip(found.as_slice().as_chunks::<2>().0.iter())
    {
        judged[*slot as usize * 2] = pair[0];
        judged[*slot as usize * 2 + 1] = pair[1];
    }
    judged
}

/// `GSPropTaunts.observe`, `meter` and `due` for one hider: the meter, and whether they are made
/// to taunt.
fn watch(
    state: &mut VarDictionary,
    id: &Variant,
    at: Vector3,
    now: f64,
    after: f64,
    radius: f64,
    cooldown: f64,
) -> (f64, bool) {
    let mut mine: VarDictionary = state
        .get(id)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    if mine.is_empty() {
        mine = vdict! { "anchor" => at, "since" => now, "last" => f64::NEG_INFINITY, "length" => 0.0_f64 };
        state.set(id, &mine);
    } else {
        let anchor: Vector3 = mine
            .get("anchor")
            .and_then(|v| v.try_to().ok())
            .unwrap_or(at);
        if f64::from(anchor.distance_to(at)) > radius {
            mine.set("anchor", at);
            mine.set("since", now);
        }
    }
    let number = |key: &str| {
        mine.get(key)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0)
    };
    if after <= 0.0 {
        return (0.0, false);
    }
    let meter = ((now - number("since")).max(0.0) / after).clamp(0.0, 1.0);
    let ready_in = (number("last") + number("length") + cooldown - now).max(0.0);
    (meter, meter >= 1.0 && ready_in <= 0.0)
}
