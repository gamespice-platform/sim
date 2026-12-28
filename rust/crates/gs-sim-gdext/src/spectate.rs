//! `GSSimSpectate`: a tick's walk over the spectators, which names those something happened to, and what. GameSpice
//! Spectate's `gs_spectator_manager.gd` `_sweep` and `gs_spectator_host.gd` `advance_client` act on what it names and have
//! no walk of their own; the rules are `gs_sim_players::spectate`.

use crate::roster_tick::field;
use godot::builtin::{AnyDictionary, Dictionary, VarDictionary};
use godot::prelude::*;
use gs_sim_players::spectate::{self, Look};
use std::cell::RefCell;
use std::collections::HashMap;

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
}

impl GSSimSpectate {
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
        alive.is_valid() && alive.call(&[key.to_variant()]).booleanize()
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
        side.call(&[key.to_variant()]).try_to().unwrap_or(0)
    }
}
