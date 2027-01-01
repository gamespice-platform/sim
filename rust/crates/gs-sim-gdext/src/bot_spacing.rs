//! `GSSimBotSpacing`: bots steered off the team mates they would walk inside, over the game's own players, bots and
//! commands. Fatal Contact's `fc_bot_spacing.gd` (`driven`, `turn`) around gs-bot's `GSBotSpacing` is the specification.

use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_crowd::spacing::{Spacing, nudge};
use gs_sim_math::Vec3;
use std::collections::HashMap;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read, written and called here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* }
            }
        }
    };
}

names! {
    // A player.
    controller, state, health, alive, position, player_id, is_grounded, team_of, _f,
    // A command.
    r#move, yaw, pitch, buttons, duplicate_command,
    // A net.
    last_move, last_fire, last_view_lag, last_view_back, last_view_tick, last_view_base,
}

/// A living player who may be in somebody's way.
struct Body {
    key: InstanceId,
    id: i64,
    state: Gd<Object>,
}

/// The command a crowded bot gets instead of its own.
struct Turn {
    row: usize,
    id: i64,
    from: Gd<Object>,
    stick: Vector2,
    yaw: f64,
    pitch: f64,
    buttons: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotSpacing {
    #[init(val = Names::new())]
    k: Names,
    spacing: Spacing,
    /// A mod's own spacing (`GSBotSpacing` with hooks of its own), asked for the pushes and the nudges; null for none.
    #[var]
    asked: Option<Gd<Object>>,
    /// The state script whose `position` is read off its columns ([method stock_state]).
    stock: Option<InstanceId>,
    /// Per player row, the state read last and whether it is a stock one.
    known: Vec<(InstanceId, bool)>,
}

#[godot_api]
impl GSSimBotSpacing {
    /// The script (gs-player-controller's `GSFpsState`) whose `position` getter is its columns' (`_f`) first three: a state with
    /// exactly this script is read without a script call, one that extends it, or any while this is null, through `position`.
    #[func]
    fn stock_state(&mut self, state: Option<Gd<Script>>) {
        crate::calls::hit("GSSimBotSpacing.stock_state");
        self.stock = state.map(|s| s.instance_id());
        self.known.clear();
    }

    /// [param moves], one per bot of [param bots], with each grounded bot that has a team mate within [param radius] metres
    /// given its own turned copy, kept in [param turned] by player id; the command it had is not written. Sides are asked of
    /// [param game]'s `team_of`, 0 being none, and only for players who stand close to another. Returns how many were turned,
    /// or -1 with nothing written when an object is not what it should be.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn turn(
        &mut self,
        game: Gd<Object>,
        players: AnyArray,
        bots: AnyArray,
        moves: AnyArray,
        turned: AnyDictionary,
        radius: f64,
        weight: f64,
    ) -> i64 {
        crate::calls::hit("GSSimBotSpacing.turn");
        let Some(turns) = self.read(game, &players, &bots, &moves, radius, weight) else {
            return -1;
        };
        let target = moves.to_variant();
        for turn in &turns {
            let command = self.own(turn, &turned);
            // `AnyArray` has no `set`; the engine's own, on the Variant, writes to the same array.
            target.call("set", &[(turn.row as i64).to_variant(), command]);
        }
        turns.len() as i64
    }

    /// [method turn] over the `last_move` of [param nets], one per bot of [param bots], each left as a command seen without
    /// view lag.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drive(
        &mut self,
        game: Gd<Object>,
        players: AnyArray,
        bots: AnyArray,
        nets: AnyArray,
        turned: AnyDictionary,
        radius: f64,
        weight: f64,
    ) -> i64 {
        crate::calls::hit("GSSimBotSpacing.drive");
        let mut held: Vec<Gd<Object>> = Vec::with_capacity(nets.len());
        let mut moves = VarArray::new();
        for net in nets.iter_shared() {
            let Ok(net) = net.try_to::<Gd<Object>>() else {
                return -1;
            };
            moves.push(&net.get(&self.k.last_move));
            held.push(net);
        }
        let Some(turns) = self.read(game, &players, &bots, &moves, radius, weight) else {
            return -1;
        };
        for net in &mut held {
            self.unlagged(net);
        }
        for turn in &turns {
            let command = self.own(turn, &turned);
            held[turn.row].set(&self.k.last_move, &command);
        }
        turns.len() as i64
    }

    /// The decided commands of a tick in one pass: [param made] holds one [move, fire] pair per bot of [param bots]. Each
    /// net gets its pair as a command seen without view lag, a crowded grounded bot its own turned copy of the move, as
    /// `GSSimRosterBots.drive` and then [method drive] leave them, each field written once. Returns how many were turned, or
    /// -1 with nothing written when an object is not what it should be.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drive_made(
        &mut self,
        game: Gd<Object>,
        players: AnyArray,
        bots: AnyArray,
        nets: AnyArray,
        made: AnyArray,
        turned: AnyDictionary,
        radius: f64,
        weight: f64,
    ) -> i64 {
        crate::calls::hit("GSSimBotSpacing.drive_made");
        if nets.len() != made.len() || nets.len() != bots.len() {
            return -1;
        }
        let mut held: Vec<Gd<Object>> = Vec::with_capacity(nets.len());
        let mut steps: Vec<Variant> = Vec::with_capacity(nets.len());
        let mut shots: Vec<Variant> = Vec::with_capacity(nets.len());
        let mut moves = VarArray::new();
        for (net, pair) in nets.iter_shared().zip(made.iter_shared()) {
            let (Ok(net), Ok(pair)) = (net.try_to::<Gd<Object>>(), pair.try_to::<AnyArray>())
            else {
                return -1;
            };
            let (Some(step), Some(shot)) = (pair.get(0), pair.get(1)) else {
                return -1;
            };
            moves.push(&step);
            held.push(net);
            steps.push(step);
            shots.push(shot);
        }
        let Some(turns) = self.read(game, &players, &bots, &moves, radius, weight) else {
            return -1;
        };
        for turn in &turns {
            steps[turn.row] = self.own(turn, &turned);
        }
        let k = &self.k;
        for ((net, step), shot) in held.iter_mut().zip(&steps).zip(&shots) {
            net.set(&k.last_move, step);
            net.set(&k.last_fire, shot);
            self.unlagged(net);
        }
        turns.len() as i64
    }
}

impl GSSimBotSpacing {
    /// Leaves `net`'s command as one seen without view lag.
    fn unlagged(&self, net: &mut Gd<Object>) {
        let k = &self.k;
        put(net, &k.last_view_lag, -1.0_f64);
        for name in [&k.last_view_back, &k.last_view_tick, &k.last_view_base] {
            put(net, name, -1_i64);
        }
    }

    /// Who has to turn and to what; `None` when an object is not what it should be.
    fn read(
        &mut self,
        mut game: Gd<Object>,
        players: &AnyArray,
        bots: &AnyArray,
        moves: &AnyArray,
        radius: f64,
        weight: f64,
    ) -> Option<Vec<Turn>> {
        if bots.len() != moves.len() {
            return None;
        }
        if radius <= 0.0 || bots.is_empty() {
            return Some(Vec::new());
        }
        let k = &self.k;
        let mut bodies = Vec::with_capacity(players.len());
        let mut at = Vec::with_capacity(players.len());
        if self.stock.is_some() && self.known.len() < players.len() {
            let none = InstanceId::from_i64(i64::MAX);
            self.known.resize(players.len(), (none, false));
        }
        for (row, player) in players.iter_shared().enumerate() {
            let player: Gd<Object> = player.try_to().ok()?;
            // Read first: what has no id is no player, while one without a controller has no body yet.
            let id: i64 = field(&player, &k.player_id)?;
            let controller = player.get(&k.controller);
            if controller.is_nil() {
                continue;
            }
            let state = controller.try_to::<Gd<Object>>().ok()?.get(&k.state);
            if state.is_nil() || !field::<bool>(&field(&player, &k.health)?, &k.alive)? {
                continue;
            }
            let state: Gd<Object> = state.try_to().ok()?;
            let plain = self.stock.is_some() && {
                let id = state.instance_id_unchecked();
                let known = &mut self.known[row];
                if known.0 != id {
                    *known = (
                        id,
                        state.get_script().map(|s| s.instance_id()) == self.stock,
                    );
                }
                known.1
            };
            if plain {
                let cols: PackedFloat64Array = field(&state, &k._f)?;
                let [x, y, z, ..] = cols.as_slice() else {
                    return None;
                };
                at.push(Vec3::new(*x as f32, *y as f32, *z as f32));
            } else {
                let here: Vector3 = crate::fps_state::field(&state, "position")?;
                at.push(Vec3::new(here.x, here.y, here.z));
            }
            bodies.push(Body {
                key: player.instance_id_unchecked(),
                id,
                state,
            });
        }
        // Only those near somebody are asked their side: a push needs a neighbour.
        let mut asked = self.asked.clone();
        // A mod's own spacing may look further than the radius: it is given everybody.
        if asked.is_none() {
            let crowded = self.spacing.crowded(&at, radius);
            let mut close = crowded.iter();
            bodies.retain(|_| *close.next().unwrap_or(&false));
            let mut close = crowded.iter();
            at.retain(|_| *close.next().unwrap_or(&false));
        }
        if bodies.is_empty() {
            return Some(Vec::new());
        }
        let ids: Vec<i64> = bodies.iter().map(|b| b.id).collect();
        let mut groups = Vec::with_capacity(ids.len());
        for id in &ids {
            let team: i64 = if crate::fc_tick::who::is_fc(&game) {
                crate::fc_tick::who::side(&mut game, *id)
            } else {
                game.call(&k.team_of, &[id.to_variant()]).try_to().ok()?
            };
            groups.push(if team > 0 { team as i32 } else { -1 });
        }
        let pushes = match &mut asked {
            Some(asked) => {
                asked.set("radius", &radius.to_variant());
                let at: PackedVector3Array =
                    at.iter().map(|p| Vector3::new(p.x, p.y, p.z)).collect();
                let args = [
                    PackedInt64Array::from(ids.as_slice()).to_variant(),
                    at.to_variant(),
                    PackedInt32Array::from(groups.as_slice()).to_variant(),
                ];
                let pushes: PackedVector3Array = asked.call("pushes", &args).try_to().ok()?;
                if pushes.len() != ids.len() {
                    return None;
                }
                pushes
                    .as_slice()
                    .iter()
                    .map(|p| Vec3::new(p.x, p.y, p.z))
                    .collect()
            }
            None => self.spacing.pushes(&ids, &at, &groups, radius),
        };
        let row_of: HashMap<InstanceId, usize> =
            bodies.iter().enumerate().map(|(i, b)| (b.key, i)).collect();
        let mut turns = Vec::new();
        for (row, (bot, from)) in bots.iter_shared().zip(moves.iter_shared()).enumerate() {
            let body = bot
                .object_id_unchecked()
                .and_then(|key| row_of.get(&key).copied());
            let Some(i) = body.filter(|&i| pushes[i] != Vec3::default()) else {
                continue;
            };
            if from.is_nil()
                || !bodies[i]
                    .state
                    .call(&k.is_grounded, &[])
                    .try_to::<bool>()
                    .ok()?
            {
                continue;
            }
            let from: Gd<Object> = from.try_to().ok()?;
            let stick: Vector2 = field(&from, &k.r#move)?;
            let yaw: f64 = crate::fps_state::field(&from, "yaw")?;
            let to = match &mut asked {
                Some(asked) => {
                    let push = Vector3::new(pushes[i].x, pushes[i].y, pushes[i].z);
                    let args = [stick.to_variant(), yaw.to_variant(), push.to_variant()];
                    let to: Vector2 = asked.call("nudge", &args).try_to().ok()?;
                    [to.x, to.y]
                }
                None => nudge([stick.x, stick.y], yaw, pushes[i], weight),
            };
            turns.push(Turn {
                row,
                id: ids[i],
                stick: Vector2::new(to[0], to[1]),
                yaw,
                pitch: field(&from, &k.pitch)?,
                buttons: field(&from, &k.buttons)?,
                from,
            });
        }
        Some(turns)
    }

    /// The bot's own command with `turn` in it, made from the one it had the first time.
    fn own(&self, turn: &Turn, turned: &AnyDictionary) -> Variant {
        let k = &self.k;
        let mut held = turned.get(turn.id).unwrap_or_default();
        if held.is_nil() {
            held = turn.from.clone().call(&k.duplicate_command, &[]);
            turned
                .to_variant()
                .call("set", &[turn.id.to_variant(), held.clone()]);
        }
        if let Ok(mut mine) = held.try_to::<Gd<Object>>() {
            put(&mut mine, &k.yaw, turn.yaw);
            put(&mut mine, &k.pitch, turn.pitch);
            put(&mut mine, &k.buttons, turn.buttons);
            put(&mut mine, &k.r#move, turn.stick);
        }
        held
    }
}
