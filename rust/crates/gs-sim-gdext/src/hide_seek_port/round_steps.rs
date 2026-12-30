//! The whole steps of a Hide & Seek tick that need the game itself: the players' walk, the stomps and the lights a map sets.
//! What follows from one (a stomp's damage) is still the game's own event, called by name.

use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::classes::Script;
use godot::prelude::*;

use super::GSSimHideRound;
use crate::any_dict;
use crate::deathrun_port::Obj;
use crate::names::{held, names, read, read_dict, write};

names!(Keys {
    _behaviours,
    _on_lights_asked,
    _on_stomped,
    _tick,
    authoritative,
    body_rules,
    combat,
    enabled,
    flashlight,
    flashlight_ready,
    hull_view,
    map,
    min_speed,
    move_tick,
    on,
    phase,
    players,
    rules,
    script,
    solid,
    step_against_view,
    stomp,
    tick,
    tick_rate,
    toys,
    unlag,
    views,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The game's `Phase.IDLE`: between rounds.
const IDLE: i64 = 0;

#[godot_api(secondary)]
impl GSSimHideRound {
    /// Everybody's walk, one tick: [`Self::gather`], then the one walk of `rows` (gs-player-controller's roster rows). The
    /// tick a toy throws somebody, each of `seated` goes through `game.step_against_view` instead, where the throw is
    /// taken. A fall fast enough to stomp is noted in `falls`, by the ids of `ids` (the rows' order).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step_rows(
        &self,
        game: Gd<Object>,
        rows: Gd<Object>,
        seated: AnyArray,
        ids: AnyArray,
        tick: i64,
        delta: f64,
        falls: AnyDictionary,
        own_launch: bool,
    ) {
        crate::calls::hit("GSSimHideRound.step_rows");
        let (mut game, mut rows) = (game, rows);
        KEYS.with(|k| {
            let fast = held::<Object>(&game, &k.stomp)
                .and_then(|stomp| held::<Object>(&stomp, &k.rules))
                .filter(|rules| read(rules, &k.enabled))
                .map_or(f64::INFINITY, |rules| read(&rules, &k.min_speed));
            let unlagged = held::<Object>(&game, &k.body_rules)
                .is_some_and(|rules| read(&rules, &k.solid) && read(&rules, &k.unlag));
            let behaviours = held::<Object>(&game, &k.hull_view)
                .filter(|_| unlagged)
                .map_or_else(Variant::nil, |hulls| hulls.get(&k._behaviours));
            let toys = held::<Object>(&game, &k.map).and_then(|map| held::<Object>(&map, &k.toys));
            let seen = !behaviours.is_nil();
            let gathered = self.gather(
                read_dict(&game, &k.players),
                ids.clone(),
                tick,
                delta,
                fast,
                behaviours,
                toys,
                own_launch,
            );
            let falling: VarDictionary = gathered.at(1).to();
            if !falling.is_empty() {
                any_dict::edit(falls, |falls| {
                    for (id, speed) in falling.iter_shared() {
                        falls.set(&id, &speed);
                    }
                });
            }
            let on: PackedByteArray = gathered.at(0).to();
            if gathered.at(2).booleanize() {
                for (row, player) in seated.iter_shared().enumerate() {
                    let Ok(player) = player.try_to::<Obj>() else {
                        continue;
                    };
                    if on.get(row).unwrap_or(0) == 0 {
                        continue;
                    }
                    let walk = Callable::from_object_method(&player, &k.move_tick)
                        .bind(&[tick.to_variant(), delta.to_variant()]);
                    game.call(
                        &k.step_against_view,
                        &[
                            ids.get(row).unwrap_or_default(),
                            tick.to_variant(),
                            walk.to_variant(),
                        ],
                    );
                }
                return;
            }
            rows.set(&k.on, &on.to_variant());
            if seen {
                rows.set(&k.views, &gathered.at(3));
            }
            rows.call(&k.tick, &[tick.to_variant(), delta.to_variant()]);
        });
    }

    /// Everybody of `falls` who came down on a head: `game._on_stomped(player, victim)` for each. `player` and `stomp` are the
    /// stock scripts: a class of a game's own is asked for its hull, and a stomp of its own is given every hull. `falls`
    /// is emptied, whether anybody could be stomped or not.
    #[func]
    fn resolve_stomps(
        &self,
        game: Gd<Object>,
        falls: AnyDictionary,
        player: Option<Gd<Script>>,
        stomp: Option<Gd<Script>>,
    ) {
        crate::calls::hit("GSSimHideRound.resolve_stomps");
        if falls.is_empty() {
            return;
        }
        let (mut game, mut falls) = (game, falls);
        KEYS.with(|k| {
            let rule = held::<Object>(&game, &k.stomp).filter(|stomp| {
                held::<Object>(stomp, &k.rules).is_some_and(|rules| read(&rules, &k.enabled))
            });
            let plays = read::<bool>(&game, &k.authoritative)
                && held::<Object>(&game, &k.combat).is_some()
                && read::<i64>(&game, &k.phase) != IDLE;
            if let Some(rule) = rule.filter(|_| plays) {
                let paired = held::<Script>(&rule, &k.script) == stomp;
                let hits = self.stomp_hits(
                    read_dict(&game, &k.players),
                    falls.clone(),
                    rule,
                    paired,
                    player,
                    read(&game, &k._tick),
                    read(&game, &k.tick_rate),
                );
                for hit in hits.iter_shared() {
                    let hit: VarArray = hit.to();
                    game.call(&k._on_stomped, &[hit.at(0), hit.at(1)]);
                }
            }
        });
        falls.clear();
    }

    /// The light of everybody the map has not set yet, as `game._on_lights_asked()` says; it is asked once, and only when
    /// there is somebody.
    #[func]
    fn light_up(&self, game: Gd<Object>, players: AnyDictionary) {
        crate::calls::hit("GSSimHideRound.light_up");
        let mut game = game;
        KEYS.with(|k| {
            let mut lit = None;
            for (_, player) in players.iter_shared() {
                let Ok(mut player) = player.try_to::<Obj>() else {
                    continue;
                };
                if read::<bool>(&player, &k.flashlight_ready) {
                    continue;
                }
                let on =
                    *lit.get_or_insert_with(|| game.call(&k._on_lights_asked, &[]).booleanize());
                write(&mut player, &k.flashlight_ready, true);
                write(&mut player, &k.flashlight, on);
            }
        });
    }
}
