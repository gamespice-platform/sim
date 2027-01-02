//! The game template's coin grab (gs-game-template `tpl_game.gd`): move and collect for every player, in one call.
//!
//! `tick` is the offline and server tick. `input` and `simulate` are what `GSSimNetPlayerWork` hands the netcode's
//! per-player calls to: the server runs the whole game on the first player of a tick, an owning client predicts its
//! own player. `present` writes what the netcode holds onto every player once a frame.
//!
//! The game's rules stay calls into its script, made only for a coin that is touched: `can_be_harmed` (the choke
//! point), `_free_spot`, and the `coin_moved` and `scored` signals.
//!
//! Every method takes `&self`: a signal handler may call back into the same object.

pub(crate) mod client;

use std::cell::Cell;

use godot::prelude::*;

struct Names {
    position: StringName,
    intent: StringName,
    drawn_from: StringName,
    drawn_two_back: StringName,
    score: StringName,
    id: StringName,
    players: StringName,
    size: StringName,
    game: StringName,
    player: StringName,
    identity: StringName,
    net_x: StringName,
    net_y: StringName,
    net_score: StringName,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            position: "position".into(),
            intent: "intent".into(),
            drawn_from: "drawn_from".into(),
            drawn_two_back: "drawn_two_back".into(),
            score: "score".into(),
            id: "id".into(),
            players: "players".into(),
            size: "size".into(),
            game: "game".into(),
            player: "player".into(),
            identity: "identity".into(),
            net_x: "net_x".into(),
            net_y: "net_y".into(),
            net_score: "net_score".into(),
        }
    }
}

fn vector(object: &Gd<Object>, name: &StringName) -> Vector2 {
    object
        .get(name)
        .try_to::<Vector2>()
        .unwrap_or(Vector2::ZERO)
}

fn object(of: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    of.get(name).try_to::<Gd<Object>>().ok()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCoinGrab {
    names: Names,
    /// Units per second at full stick, and the two radii: the game's constants.
    speed: Cell<f32>,
    player_radius: Cell<f32>,
    coin_radius: Cell<f32>,
    /// The last tick the server ran the game for.
    last_tick: Cell<Option<i64>>,
    _base: Base<RefCounted>,
}

impl GSSimCoinGrab {
    fn stepped(&self, from: Vector2, intent: Vector2, delta: f64, walls: Vector2) -> Vector2 {
        let length = intent.length();
        let stick = if length > 1.0 {
            intent / length
        } else {
            intent
        };
        let moved = from + stick * self.speed.get() * delta as f32;
        let edge = self.player_radius.get();
        // Not `clamp`: it panics on walls narrower than a body.
        Vector2::new(
            moved.x.max(edge).min(walls.x - edge),
            moved.y.max(edge).min(walls.y - edge),
        )
    }

    /// One tick of `who` from `from`, remembering where it began for `drawn_position`.
    fn move_from(
        &self,
        who: &mut Gd<Object>,
        from: Vector2,
        delta: f64,
        walls: Vector2,
    ) -> Vector2 {
        let names = &self.names;
        let before = who.get(&names.drawn_from);
        who.set(&names.drawn_two_back, &before);
        who.set(&names.drawn_from, &from.to_variant());
        let to = self.stepped(from, vector(who, &names.intent), delta, walls);
        who.set(&names.position, &to.to_variant());
        to
    }

    /// The first coin `who` touches, taken; its index, or -1.
    fn grab(&self, game: &mut Gd<Object>, who: &mut Gd<Object>) -> i64 {
        if !game.get("authoritative").booleanize() {
            return -1;
        }
        let Ok(mut coins) = game.get("coins").try_to::<Array<Vector2>>() else {
            return -1;
        };
        let at = vector(who, &self.names.position);
        let reach = self.player_radius.get() + self.coin_radius.get();
        let Some(index) = (0..coins.len()).find(|&i| at.distance_to(coins.at(i)) <= reach) else {
            return -1;
        };
        // Asked only of a player touching a coin; a game's override and its gate both answer here.
        let id = who.get(&self.names.id);
        #[cfg(all(feature = "net_core", feature = "net_bits", feature = "snapshot"))]
        let allowed = if crate::gs_net::template::game::stock(game) {
            crate::gs_net::template::game::allowed(game, &id)
        } else {
            game.call("can_be_harmed", std::slice::from_ref(&id))
                .booleanize()
        };
        #[cfg(not(all(feature = "net_core", feature = "net_bits", feature = "snapshot")))]
        let allowed = game
            .call("can_be_harmed", std::slice::from_ref(&id))
            .booleanize();
        if !allowed {
            return -1;
        }
        let value = game
            .get("config")
            .try_to::<Gd<Object>>()
            .map_or(0, |config| {
                config
                    .get("coin_value")
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0)
            });
        let score = who
            .get(&self.names.score)
            .try_to_relaxed::<i64>()
            .unwrap_or(0)
            + value;
        who.set(&self.names.score, &score.to_variant());
        let collected = game.get("collected").try_to_relaxed::<i64>().unwrap_or(0);
        game.set("collected", &(collected + 1).to_variant());
        #[cfg(all(feature = "net_core", feature = "net_bits", feature = "snapshot"))]
        let spot = if crate::gs_net::template::game::stock(game) {
            crate::gs_net::template::game::spot(game)
        } else {
            game.call("_free_spot", &[]).try_to().unwrap_or_default()
        };
        #[cfg(not(all(feature = "net_core", feature = "net_bits", feature = "snapshot")))]
        let Ok(spot) = game.call("_free_spot", &[]).try_to::<Vector2>() else {
            return -1;
        };
        coins.set(index, spot);
        game.emit_signal(
            "coin_moved",
            &[(index as i64).to_variant(), spot.to_variant()],
        );
        game.emit_signal("scored", &[id, score.to_variant()]);
        index as i64
    }

    /// Everybody, in the game's insertion order: the order every machine simulates in.
    fn run(&self, game: &mut Gd<Object>, delta: f64) {
        let Ok(players) = game.get(&self.names.players).try_to::<VarDictionary>() else {
            return;
        };
        let walls = vector(game, &self.names.size);
        // A copy of the values: a `scored` handler may add or remove a player.
        for value in players.values_array().iter_shared() {
            let Ok(mut who) = value.try_to::<Gd<Object>>() else {
                continue;
            };
            let from = vector(&who, &self.names.position);
            self.move_from(&mut who, from, delta, walls);
            self.grab(game, &mut who);
        }
    }

    /// The node follows the player: the netcode reads the node to judge distance and error.
    fn place(identity: &Gd<Object>, position: Vector2) {
        if let Ok(mut node) = identity.get("entity").try_to::<Gd<Node2D>>() {
            node.set_position(position);
        }
    }
}

#[godot_api]
impl GSSimCoinGrab {
    /// Once: the game's speed and radii.
    #[func]
    pub(crate) fn setup(&self, speed: f64, player_radius: f64, coin_radius: f64) {
        crate::calls::hit("GSSimCoinGrab.setup");
        self.speed.set(speed as f32);
        self.player_radius.set(player_radius as f32);
        self.coin_radius.set(coin_radius as f32);
    }

    /// Where somebody at `from` ends up after one tick of `intent`, within `walls`.
    #[func]
    pub(crate) fn step(
        &self,
        from: Vector2,
        intent: Vector2,
        delta: f64,
        walls: Vector2,
    ) -> Vector2 {
        crate::calls::hit("GSSimCoinGrab.step");
        self.stepped(from, intent, delta, walls)
    }

    /// One tick of one player's movement.
    #[func]
    pub(crate) fn move_player(&self, mut who: Gd<Object>, delta: f64, walls: Vector2) {
        crate::calls::hit("GSSimCoinGrab.move_player");
        let from = vector(&who, &self.names.position);
        self.move_from(&mut who, from, delta, walls);
    }

    /// The first coin `who` touches, on the authority; its index, or -1.
    #[func]
    pub(crate) fn collect(&self, mut game: Gd<Object>, mut who: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimCoinGrab.collect");
        self.grab(&mut game, &mut who)
    }

    /// One tick for everybody: move, then collect.
    #[func]
    pub(crate) fn tick(&self, mut game: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimCoinGrab.tick");
        self.run(&mut game, delta);
    }

    /// `GSSimNetPlayerWork.input_by`: one command's intent onto its player.
    #[func]
    pub(crate) fn input(&self, behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimCoinGrab.input");
        let Some(mut who) = object(&behaviour, &self.names.player) else {
            return;
        };
        // Not the game's command: nothing to take.
        let Ok(intent) = input.get("move").try_to::<Vector2>() else {
            return;
        };
        who.set(&self.names.intent, &intent.to_variant());
    }

    /// `GSSimNetPlayerWork.step_by`, whose `scale` object is the game. The authority ticks the whole game once a
    /// tick (every input is taken before any player is simulated) and writes each behaviour's values. A client
    /// predicts its own player from the net values, which hold its prediction or what the server rewound it to;
    /// it never collects, and the score stays the server's.
    #[func]
    pub(crate) fn simulate(
        &self,
        mut behaviour: Gd<Object>,
        tick: i64,
        delta: f64,
        _scale: Variant,
    ) {
        crate::calls::hit("GSSimCoinGrab.simulate");
        let names = &self.names;
        let (Some(mut who), Some(identity), Some(mut game)) = (
            object(&behaviour, &names.player),
            object(&behaviour, &names.identity),
            object(&behaviour, &names.game),
        ) else {
            return;
        };
        let position = if identity.get("is_authoritative").booleanize() {
            if self.last_tick.get() != Some(tick) {
                self.last_tick.set(Some(tick));
                self.run(&mut game, delta);
            }
            let position = vector(&who, &names.position);
            behaviour.set(&names.net_score, &who.get(&names.score));
            position
        } else {
            let from = Vector2::new(
                behaviour
                    .get(&names.net_x)
                    .try_to_relaxed::<f64>()
                    .unwrap_or(0.0) as f32,
                behaviour
                    .get(&names.net_y)
                    .try_to_relaxed::<f64>()
                    .unwrap_or(0.0) as f32,
            );
            who.set(&names.score, &behaviour.get(&names.net_score));
            let walls = vector(&game, &names.size);
            self.move_from(&mut who, from, delta, walls)
        };
        behaviour.set(&names.net_x, &(position.x as f64).to_variant());
        behaviour.set(&names.net_y, &(position.y as f64).to_variant());
        Self::place(&identity, position);
    }

    /// Once a frame on a client, after the netcode interpolated: every player (player id to behaviour) takes what
    /// the netcode holds. A predicted player's node is left alone, the netcode reads it to measure the error.
    #[func]
    fn present(&self, nets: VarDictionary) {
        crate::calls::hit("GSSimCoinGrab.present");
        let names = &self.names;
        for value in nets.values_array().iter_shared() {
            let Ok(behaviour) = value.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(mut who) = object(&behaviour, &names.player) else {
                continue;
            };
            let position = Vector2::new(
                behaviour
                    .get(&names.net_x)
                    .try_to_relaxed::<f64>()
                    .unwrap_or(0.0) as f32,
                behaviour
                    .get(&names.net_y)
                    .try_to_relaxed::<f64>()
                    .unwrap_or(0.0) as f32,
            );
            who.set(&names.position, &position.to_variant());
            who.set(&names.score, &behaviour.get(&names.net_score));
            if let Some(identity) = object(&behaviour, &names.identity)
                && !identity.get("predicted").booleanize()
            {
                Self::place(&identity, position);
            }
        }
    }
}
