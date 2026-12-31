//! `GSSimSpectate`: a tick of GameSpice Spectate's manager and of a client's host, whole ([method advance],
//! [method client_step]): the script is asked who is there, and called for a viewer something happened to. The rules are
//! `gs_sim_players::spectate`.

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
    _after_death_cam,
    _hand_over,
    _retarget,
    _ring,
    _swept,
    _tick,
    _views,
    _wake,
    alive_fn,
    authoritative,
    bits,
    delay_ticks,
    history,
    key,
    native,
    on_spawn,
    participants_fn,
    plain_fn,
    players_fn,
    pose_fn,
    recheck_ticks,
    rules,
    stop,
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
            let (Ok(key), Ok(view)) = (key.try_to::<GString>(), view.try_to::<Gd<Object>>()) else {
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
            let (Ok(key), Ok(view)) = (name.try_to::<GString>(), view.try_to::<Gd<Object>>())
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
                manager.call(&k.stop, std::slice::from_ref(&name));
                seen.call("erase", &[name]);
            } else if this.bind().alive(key) {
                if seen_dead.contains_key(&name) {
                    seen.call("erase", std::slice::from_ref(&name));
                    manager.call(&k.on_spawn, &[name]);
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
            ask.call(&[])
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
        let bits = alive::<Object>(manager, &k.native)
            .and_then(|mut n| n.call(&k.bits, &[rules.to_variant()]).try_to().ok())
            .unwrap_or(0);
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
            let of = view.to_variant();
            match what {
                1 => {
                    if was == spectate::DEATH_CAM {
                        manager.call(&k._after_death_cam, &[of, tick.to_variant()]);
                    } else {
                        manager.call(&k._hand_over, &[of]);
                    }
                    manager.emit_signal(&k.timed_out, &[view.get(&k.key), was.to_variant()]);
                }
                // Roaming was turned off while somebody was out in the level: back onto a player.
                2 => {
                    let why = StringName::from("roaming_off");
                    manager.call(&k._retarget, &[of, why.to_variant()]);
                }
                // The target left or died: a spectator of nothing reports it as a freeze.
                _ => {
                    let why = StringName::from("unavailable");
                    manager.call(&k._retarget, &[of, why.to_variant()]);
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
        let known = self.is_plain.call(&[player.to_variant()]).booleanize();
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
            .try_to()
            .unwrap_or(0)
    }
}
