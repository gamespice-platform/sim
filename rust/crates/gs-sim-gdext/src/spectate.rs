//! GameSpice Spectate's manager and client host. The same rules drive death
//! cameras, timed handovers, retargeting and returns to play.

pub(crate) mod manager;
use crate::names::{alive, names, read, read_dict};
use crate::roster_tick::{field, put};
use crate::spectate_history::GSSimSpectateHistory;
use godot::builtin::{AnyDictionary, Dictionary, VarDictionary};
use godot::prelude::*;
use gs_sim_players::spectate::{self, Look};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

names!(Names {
    _ring,
    _swept,
    _tick,
    _views,
    _wake,
    alive_fn,
    authoritative,
    delay_ticks,
    history,
    key,
    native,
    participants_fn,
    plain_fn,
    players_fn,
    pose_fn,
    recheck_ticks,
    rules,
    target_filter,
    team_fn,
    timed_out,
});

thread_local!(static NAMES: Rc<Names> = Rc::default());

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpectate {
    #[init(val = [Callable::invalid(), Callable::invalid()])]
    ask: [Callable; 2],
    /// The game's player objects by int id, read for `health.alive`; `None` asks the game.
    players: Option<VarDictionary>,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    plain: RefCell<HashMap<InstanceId, bool>>,
    #[init(val = ["mode", "until_tick", "target", "health", "alive"].map(StringName::from))]
    k: [StringName; 5],
}

const FIXED: i64 = 3;
const MODE: usize = 0;
const UNTIL: usize = 1;
const TARGET: usize = 2;
const HEALTH: usize = 3;
const ALIVE: usize = 4;

#[godot_api]
impl GSSimSpectate {
    #[constant]
    const API: i64 = 1;

    /// [param alive] and [param side] answer for a key as the manager's `alive_fn` and `team_fn`. A [param players]
    /// Dictionary (int id to an object with `health.alive`, one it lacks is dead) is read instead of asking
    /// [param alive]; the Dictionary is kept, not copied. Null asks. [param is_plain] answers whether a player (asked once a
    /// script) may be read so; [param alive] is asked for any other. Unset, all may.
    #[func]
    fn setup(&mut self, alive: Callable, side: Callable, players: Variant, is_plain: Callable) {
        crate::calls::hit("GSSimSpectate.setup");
        self.ask = [alive, side];
        self.is_plain = is_plain;
        self.players = players.try_to::<VarDictionary>().ok();
    }

    /// What the manager's sweep has to do on [param tick]: a key of [param views] (in its order) to 1 (its timed camera ran
    /// out), 2 (it roams where that is off) or 3 (its target may not be watched any more). [param present] is who can be
    /// watched, [param rules] the bits of `gs_sim_players::spectate`, [param filter] the game's `target_filter`.
    #[func]
    fn due(
        &self,
        views: AnyDictionary,
        present: PackedStringArray,
        tick: i64,
        rules: i64,
        filter: Callable,
    ) -> Dictionary<GString, i64> {
        crate::calls::hit("GSSimSpectate.due");
        let mut out = Dictionary::<GString, i64>::new();
        for (key, view) in views.iter_shared() {
            let (Ok(key), Ok(view)) = (
                key.try_to_relaxed::<GString>(),
                view.try_to::<Gd<Object>>(),
            ) else {
                continue;
            };
            let what =
                match spectate::look(self.int(&view, MODE), self.int(&view, UNTIL), tick, rules) {
                    Look::Rest => continue,
                    Look::TimedOut => 1,
                    Look::RoamingOff => 2,
                    Look::Target => {
                        let target: GString = field(&view, &self.k[TARGET]).unwrap_or_default();
                        if target.is_empty()
                            || self.may_watch(&key, &target, &present, rules, &filter)
                        {
                            continue;
                        }
                        3
                    }
                };
            out.set(&key, what);
        }
        out
    }

    /// The tick to look again: [param every] on, or when the first timer of [param views] runs out.
    #[func]
    fn wake(&self, views: AnyDictionary, tick: i64, every: i64) -> i64 {
        crate::calls::hit("GSSimSpectate.wake");
        let timers = views
            .values_shared()
            .filter_map(|v| v.try_to::<Gd<Object>>().ok())
            .map(|v| self.int(&v, UNTIL));
        spectate::next_wake(tick, every, timers)
    }

    /// The viewers of [param views], sorted, that a client's tick has news of: gone from [param present], dead and not yet in
    /// [param seen_dead], or alive again.
    #[func]
    fn turns(
        &self,
        views: AnyDictionary,
        present: PackedStringArray,
        seen_dead: AnyDictionary,
    ) -> PackedStringArray {
        crate::calls::hit("GSSimSpectate.turns");
        let mut out = PackedStringArray::new();
        for (name, view) in views.iter_shared() {
            let (Ok(key), Ok(view)) = (
                name.try_to_relaxed::<GString>(),
                view.try_to::<Gd<Object>>(),
            )
            else {
                continue;
            };
            if self.int(&view, MODE) == spectate::NONE {
                continue;
            }
            if !present.contains(&key) || self.alive(&key) == seen_dead.contains_key(&name) {
                out.push(&key);
            }
        }
        out.sort();
        out
    }

    /// A tick of [param manager] (`GSSpectatorManager`): the delay's history on a mirror too, then the sweep on a tick that
    /// has one. A timed camera is the server's own choice and is left alone until it runs out: the freeze camera shows
    /// the killer, exactly the target `force_camera 1` forbids.
    #[func(gd_self)]
    pub(crate) fn advance(this: Gd<Self>, manager: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimSpectate.advance");
        let k = NAMES.with(Rc::clone);
        let k = &*k;
        let mut manager = manager;
        put(&mut manager, &k._tick, tick);
        let Some(rules) = alive::<Object>(&manager, &k.rules) else {
            return;
        };
        if read::<i64>(&rules, &k.delay_ticks) > 0
            && let Some(ring) = alive::<Object>(&manager, &k.history)
                .and_then(|h| alive::<GSSimSpectateHistory>(&h, &k._ring))
        {
            let pose = callable(&manager, &k.pose_fn);
            GSSimSpectateHistory::record_from(ring, tick, present(&manager, k), pose);
        }
        // A mirror is told its views; the chain and the retargeting are the server's.
        if !read::<bool>(&manager, &k.authoritative)
            || (tick < read::<i64>(&manager, &k._wake) && tick > read::<i64>(&manager, &k._swept))
        {
            return;
        }
        put(&mut manager, &k._wake, tick);
        Self::sweep(&this, &mut manager, &rules, tick, k);
        put(&mut manager, &k._swept, tick);
        // A handler of what the sweep emitted may have asked for another look.
        if read::<i64>(&manager, &k._wake) == tick {
            let every = read::<i64>(&manager, &k.recheck_ticks);
            let views = read_dict(&manager, &k._views);
            let next = this.bind().wake(views, tick, every);
            put(&mut manager, &k._wake, next);
        }
    }

    /// A tick of a client whose game emits no respawns: [method advance], then a viewer seen dead and alive again plays
    /// again, and one that left stops watching. [param seen_dead] (String to bool) is the host's and is written.
    #[func(gd_self)]
    pub(crate) fn client_step(
        this: Gd<Self>,
        manager: Gd<Object>,
        tick: i64,
        seen_dead: AnyDictionary,
    ) {
        crate::calls::hit("GSSimSpectate.client_step");
        Self::advance(this.clone(), manager.clone(), tick);
        let k = NAMES.with(Rc::clone);
        let k = &*k;
        let mut manager = manager;
        let views = read_dict(&manager, &k._views);
        let watching = views
            .values_shared()
            .filter_map(|v| v.try_to::<Gd<Object>>().ok())
            .any(|v| this.bind().int(&v, MODE) != spectate::NONE);
        if !watching {
            return;
        }
        let present = present(&manager, k);
        Self::refresh(&this, &manager, k);
        let turns = this.bind().turns(views, present.clone(), seen_dead.clone());
        let seen = seen_dead.to_variant();
        for key in turns.as_slice() {
            let name = key.to_variant();
            if !present.contains(key) {
                stop(&mut manager, key, false);
                seen.call("erase", &[name]);
            } else if this.bind().alive(key) {
                if seen_dead.contains_key(&name) {
                    seen.call("erase", std::slice::from_ref(&name));
                    stop(&mut manager, key, true);
                }
            } else if !seen_dead.contains_key(&name) {
                seen.call("set", &[name, true.to_variant()]);
                // Whoever watches this one moves on the next tick, not at the end of a sleep.
                put(&mut manager, &k._wake, -1_i64);
            }
        }
    }
}

fn callable(of: &Gd<Object>, name: &StringName) -> Callable {
    field(of, name).unwrap_or_else(Callable::invalid)
}

/// Who [param manager] says can be watched now.
fn present(manager: &Gd<Object>, k: &Names) -> PackedStringArray {
    let ask = callable(manager, &k.participants_fn);
    if !ask.is_valid() {
        return PackedStringArray::new();
    }
    crate::spectate_camera::host::participants(&ask)
        .unwrap_or_else(|| ask.call(&[]).try_to().unwrap_or_default())
}

impl GSSimSpectate {
    /// Takes the manager's callables and the game's players as they are now ([method setup]).
    fn refresh(this: &Gd<Self>, manager: &Gd<Object>, k: &Names) {
        let native = alive::<Object>(manager, &k.native);
        let of = |name| {
            native
                .as_ref()
                .map_or_else(Callable::invalid, |n| callable(n, name))
        };
        let ask = of(&k.players_fn);
        let players = if ask.is_valid() {
            crate::spectate_camera::host::games::plain(&ask).unwrap_or_else(|| ask.call(&[]))
        } else {
            Variant::nil()
        };
        this.clone().bind_mut().setup(
            callable(manager, &k.alive_fn),
            callable(manager, &k.team_fn),
            players,
            of(&k.plain_fn),
        );
    }

    /// Finds what this tick has to do and has the manager's script do it, a call a viewer something happened to.
    fn sweep(this: &Gd<Self>, manager: &mut Gd<Object>, rules: &Gd<Object>, tick: i64, k: &Names) {
        let views = read_dict(manager, &k._views);
        if views.is_empty() {
            return;
        }
        Self::refresh(this, manager, k);
        let bits = policy(manager, rules);
        let filter = callable(manager, &k.target_filter);
        let due = this
            .bind()
            .due(views.clone(), present(manager, k), tick, bits, filter);
        for (key, what) in due.iter_shared() {
            // A handler of an earlier one may have stopped or dropped it.
            let Some(view) = views
                .get(&key.to_variant())
                .and_then(|v| v.try_to::<Gd<Object>>().ok())
            else {
                continue;
            };
            let was = this.bind().int(&view, MODE);
            if was == spectate::NONE {
                continue;
            }
            match what {
                1 => {
                    transition(
                        this,
                        manager,
                        rules,
                        &view,
                        (was == spectate::DEATH_CAM).then_some(tick),
                        None,
                    );
                    manager.emit_signal(&k.timed_out, &[view.get(&k.key), was.to_variant()]);
                }
                // Roaming was turned off while somebody was out in the level: back onto a player.
                2 => {
                    let why = StringName::from("roaming_off");
                    transition(this, manager, rules, &view, None, Some(why));
                }
                // The target left or died: a spectator of nothing reports it as a freeze.
                _ => {
                    let why = StringName::from("unavailable");
                    transition(this, manager, rules, &view, None, Some(why));
                }
            }
        }
    }

    fn int(&self, view: &Gd<Object>, name: usize) -> i64 {
        field(view, &self.k[name]).unwrap_or(-1)
    }

    /// The manager's `may_watch(...).ok`, which stays script for a single question.
    fn may_watch(
        &self,
        key: &GString,
        target: &GString,
        present: &PackedStringArray,
        rules: i64,
        filter: &Callable,
    ) -> bool {
        let [alive, _] = &self.ask;
        target != key
            && present.contains(target)
            && spectate::may_watch(
                rules,
                self.alive(key),
                !alive.is_valid() || self.alive(target),
                || self.side(key),
                || self.side(target),
            )
            && (!filter.is_valid()
                || filter
                    .call(&[key.to_variant(), target.to_variant()])
                    .booleanize())
    }

    fn alive(&self, key: &GString) -> bool {
        let Some(players) = &self.players else {
            return self.ask_alive(key);
        };
        let Some(player) = players
            .get(key.to_int())
            .and_then(|p| p.try_to::<Gd<Object>>().ok())
        else {
            return false;
        };
        if !self.plain(&player) {
            return self.ask_alive(key);
        }
        field::<Gd<Object>>(&player, &self.k[HEALTH])
            .and_then(|h| field(&h, &self.k[ALIVE]))
            .unwrap_or(false)
    }

    fn ask_alive(&self, key: &GString) -> bool {
        let [alive, _] = &self.ask;
        alive.is_valid()
            && crate::spectate_camera::host::answer(alive, key)
                .unwrap_or_else(|| alive.call(&[key.to_variant()]))
                .booleanize()
    }

    fn plain(&self, player: &Gd<Object>) -> bool {
        if !self.is_plain.is_valid() {
            return true;
        }
        let Some(script) = player.get_script() else {
            return false;
        };
        let id = script.instance_id();
        if let Some(&known) = self.plain.borrow().get(&id) {
            return known;
        }
        let known = crate::spectate_camera::host::games::plain_player(&self.is_plain, player)
            .unwrap_or_else(|| self.is_plain.call(&[player.to_variant()]).booleanize());
        self.plain.borrow_mut().insert(id, known);
        known
    }

    fn side(&self, key: &GString) -> i64 {
        let [_, side] = &self.ask;
        if !side.is_valid() {
            return 0;
        }
        crate::spectate_camera::host::answer(side, key)
            .unwrap_or_else(|| side.call(&[key.to_variant()]))
            .try_to_relaxed()
            .unwrap_or(0)
    }
}

static MANAGER: crate::stock::Stock = crate::stock::Stock::new(
    "gs_spectator_manager.gd",
    &[
        "on_death",
        "on_spawn",
        "stop",
        "view",
        "_after_death_cam",
        "_hand_over",
        "_retarget",
        "targets_for",
        "may_watch",
        "may_spectate",
        "_exists",
        "_permitted_mode",
    ],
);
fn policy(_manager: &Gd<Object>, rules: &Gd<Object>) -> i64 {
    static RULES: crate::stock::Stock = crate::stock::Stock::new(
        "gs_spectator_rules.gd",
        &["roaming_permitted", "forbids_everything"],
    );
    let own = RULES.own(rules);
    let force = rules.get("force_camera").to::<i64>();
    let asks = |method: &str| rules.clone().call(method, &[]).booleanize();
    let bit = |field: &str, mask: i64| {
        if rules.get(field).booleanize() {
            mask
        } else {
            0
        }
    };
    bit("auto_retarget", 1)
        | if own & 1 != 0 {
            i64::from(asks("roaming_permitted")) * 2
        } else if force == 0 {
            bit("allow_roaming", 2)
        } else {
            0
        }
        | bit("allow_while_alive", 4)
        | bit("allow_while_dead", 8)
        | bit("allow_unassigned", 16)
        | bit("cycle_includes_dead", 32)
        | if force == 1 { 64 } else { 0 }
        | i64::from(if own & 2 != 0 {
            asks("forbids_everything")
        } else {
            force == 2
        }) * 128
}

fn transition(
    this: &Gd<GSSimSpectate>,
    manager: &mut Gd<Object>,
    rules: &Gd<Object>,
    view: &Gd<Object>,
    at: Option<i64>,
    reason: Option<StringName>,
) {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 0xff0 != 0 {
        if let Some(reason) = reason {
            manager.call("_retarget", vslice![*view, reason]);
        } else if let Some(tick) = at {
            manager.call("_after_death_cam", vslice![*view, tick]);
        } else {
            manager.call("_hand_over", vslice![*view]);
        }
        return;
    }
    let k = NAMES.with(Rc::clone);
    let key = view.get("key").to::<GString>();
    let mut participants = present(manager, &k);
    if let Some(tick) = at {
        let killer = view.get("killer").to::<GString>();
        let freeze = rules.get("freeze_cam_ticks").to::<i64>();
        if freeze > 0 && !killer.is_empty() && participants.contains(&killer) {
            show(manager, view, spectate::FREEZE_CAM, killer, tick + freeze);
            return;
        }
    }
    participants.sort();
    let bits = policy(manager, rules);
    let filter = callable(manager, &k.target_filter);
    let next = participants.as_slice().iter().find(|name| {
        this.bind()
            .may_watch(&key, name, &participants, bits, &filter)
    });
    let mut view = view.clone();
    let from = view.get("target");
    let target = next.cloned().unwrap_or_default();
    view.set("target", &target.to_variant());
    if next.is_none() {
        view.set("mode", &FIXED.to_variant());
    } else {
        view.set("until_tick", &(-1i64).to_variant());
        if reason.is_none() || view.get("mode").to::<i64>() != spectate::CHASE || bits & 64 != 0 {
            view.set("mode", &spectate::FIRST_PERSON.to_variant());
        }
    }
    if reason.is_none() {
        view.set("until_tick", &(-1i64).to_variant());
    }
    if let Some(reason) = reason {
        manager.emit_signal("retargeted", vslice![key, from, target, reason]);
    } else {
        manager.emit_signal("view_changed", vslice![key, view.get("mode"), target]);
    }
}

fn show(manager: &mut Gd<Object>, view: &Gd<Object>, mode: i64, target: GString, until: i64) {
    let mut view = view.clone();
    view.set("mode", &mode.to_variant());
    view.set("target", &target.to_variant());
    view.set("until_tick", &until.to_variant());
    manager.emit_signal("view_changed", vslice![view.get("key"), mode, target]);
}

pub(crate) fn stop(manager: &mut Gd<Object>, key: &GString, spawning: bool) {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 6 != 0 {
        manager.call(if spawning { "on_spawn" } else { "stop" }, vslice![*key]);
        return;
    }
    if spawning {
        manager.set("_wake", &(-1i64).to_variant());
    }
    quit(manager, key);
}

/// The stock `stop`: what an override's `super` runs.
fn quit(manager: &mut Gd<Object>, key: &GString) {
    let views = manager.get("_views").to::<VarDictionary>();
    if let Some(mut view) = views.get(key).and_then(|v| v.try_to::<Gd<Object>>().ok()) {
        view.set("killer", &GString::new().to_variant());
        show(manager, &view, spectate::NONE, GString::new(), -1);
    }
}

pub(crate) fn zz_spawned(spec: &mut Gd<Object>, id: &Variant) {
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("zz_spectate.gd", &["on_spawned", "spawned"]);
    let Some(mut manager) = crate::game_frame::obj(spec, "manager") else {
        return;
    };
    if !HOST.extends(spec)
        || HOST.own(spec) != 0
        || !MANAGER.extends(&manager)
        || MANAGER.own(&manager) & 6 != 0
    {
        spec.call("on_spawned", vslice![*id]);
        return;
    }
    let key = id.stringify();
    stop(&mut manager, &key, true);
    spec.get("_seen_dead").to::<VarDictionary>().remove(&key);
}

pub(crate) fn zz_died(
    spec: &mut Gd<Object>,
    id: &Variant,
    by: &StringName,
    fell: bool,
    at: Vector3,
    height: f64,
    tick: i64,
) {
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("zz_spectate.gd", &["on_died", "death"]);
    let Some(mut manager) = crate::game_frame::obj(spec, "manager") else {
        return;
    };
    if !spec.get("authoritative").booleanize() {
        return;
    }
    if !HOST.extends(spec)
        || HOST.own(spec) != 0
        || !MANAGER.extends(&manager)
        || MANAGER.own(&manager) & 9 != 0
    {
        spec.call("on_died", vslice![*id, *by, fell, at, height, tick]);
        return;
    }
    let key = id.stringify();
    let at = if fell {
        Vector3::new(at.x, height as f32 + 4., at.z)
    } else {
        at
    };
    manager.set("_wake", &(-1i64).to_variant());
    let mut views = manager.get("_views").to::<VarDictionary>();
    let mut view = if let Some(view) = views.get(&key).and_then(|v| v.try_to::<Gd<Object>>().ok()) {
        view
    } else {
        let Some(mut script) = crate::zz_tick::global("GSSpectatorView") else {
            return;
        };
        let Ok(view) = script.call("new", vslice![key]).try_to::<Gd<Object>>() else {
            return;
        };
        views.set(&key, &view);
        view
    };
    view.set("death_position", &at.to_variant());
    view.set("killer", &by.to_string().to_variant());
    if let Ok(mut camera) = manager
        .get("_camera")
        .try_to::<Gd<crate::spectate_camera::GSSimSpectateCamera>>()
    {
        camera.bind_mut().reset(key);
    }
    let Some(rules) = crate::game_frame::obj(&manager, "rules") else {
        return;
    };
    if policy(&manager, &rules) & 128 != 0 {
        show(&mut manager, &view, FIXED, GString::new(), -1);
        return;
    }
    let ticks = rules.get("death_cam_ticks").to::<i64>();
    if ticks > 0 {
        show(
            &mut manager,
            &view,
            spectate::DEATH_CAM,
            GString::new(),
            tick + ticks,
        );
        return;
    }
    let walk = crate::game_frame::obj(&manager, "native")
        .and_then(|native| native.get("_walk").try_to::<Gd<GSSimSpectate>>().ok())
        .unwrap_or_else(GSSimSpectate::new_gd);
    GSSimSpectate::refresh(&walk, &manager, &NAMES.with(Rc::clone));
    transition(&walk, &mut manager, &rules, &view, Some(tick), None);
}
