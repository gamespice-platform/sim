//! The manager's step: every running event over the bodies and the players, then its view.

use super::facts::{
    Event, FALLOFF, TICK, WIND, Which, flat, kind_of, out, shake, stream, unit, wind as wind_of,
};
use super::{GSSimDisasters, director, under, views};
use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::ribbons::v;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CharacterBody3D, RandomNumberGenerator, RigidBody3D};
use godot::prelude::*;
use gs_sim_disasters::{Wind, blast};
use gs_sim_math::Vec3;
use std::f64::consts::TAU;

/// `GSDisasterManager.BODY_REFRESH`, and how long a pulse shakes.
const BODY_REFRESH: f64 = 1.0;
const PULSE_TIME: f64 = 2.5;
/// `GSDisasterEarthquake.PULSE_INTERVAL`, `GSDisasterTornado.DAMAGE_INTERVAL`, `GSDisasterThunderstorm.STRIKE_RATE`.
const JOLT_INTERVAL: f64 = 0.14;
const HURT_INTERVAL: f64 = 0.5;
const STRIKE_RATE: f64 = 0.22;
/// `GSDisasterThunderstorm`'s `AIMED_SHARE`, `BLAST_RADIUS` and `HIT_RADIUS`.
const AIMED_SHARE: f64 = 0.5;
const BLAST_RADIUS: f64 = 6.0;
const HIT_RADIUS: f64 = 2.5;

names!(Keys {
    authority,
    config,
    elapsed,
    kind,
    id,
    server_tick,
    strike,
    aim_point = "_aim_point",
    raycast,
    broadcast,
    blast_bodies,
    wind_at,
    _falloff,
    _events,
    _kinds,
    _views,
    _state,
    _age,
    _end,
    bodies,
    bodies_fn,
    players,
    players_fn,
    player_group = "disaster_players",
    impulse_body,
    push_player,
    player_push_fn,
    damage,
    damage_fn,
    world_node,
    _collect_bodies,
    body_group = "disaster_bodies",
    refresh,
    apply_external_velocity,
    apply_disaster_push,
    apply_disaster_damage,
    take_damage,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The steps of the manager a game's class may override.
static MANAGER: Stock = Stock::new(
    "gs_disaster_manager.gd",
    &[
        "bodies",
        "impulse_body",
        "push_player",
        "damage",
        "_collect_bodies",
        "players",
        "blast_bodies",
    ],
);
const OWN_BODIES: u32 = 1;
const OWN_IMPULSE: u32 = 2;
const OWN_PUSH: u32 = 4;
const OWN_DAMAGE: u32 = 8;
const OWN_COLLECT: u32 = 16;
const OWN_PLAYERS: u32 = 32;
const OWN_BLAST: u32 = 64;

/// The steps of a lightning strike a game's storm may override.
static STORM: Stock = Stock::new("gs_disaster_thunderstorm.gd", &["strike", "_aim_point"]);
const OWN_STRIKE: u32 = 1;
const OWN_AIM: u32 = 2;

fn events(manager: &Gd<Object>, k: &Keys) -> Vec<Gd<Object>> {
    let list = manager.get(&k._events).try_to::<AnyArray>();
    list.map(|l| l.iter_shared().filter_map(|e| e.try_to().ok()).collect())
        .unwrap_or_default()
}

/// One of the manager's own dictionaries; its values are shared.
fn table(manager: &Gd<Object>, name: &StringName) -> VarDictionary {
    manager
        .get(name)
        .try_to::<AnyDictionary>()
        .map(any_dict::read)
        .unwrap_or_default()
}

fn find(table: &VarDictionary, key: &Variant) -> Option<Gd<Object>> {
    table.get(key)?.try_to().ok()
}

fn hook(manager: &Gd<Object>, name: &StringName) -> Option<Callable> {
    let hook = manager.get(name).try_to::<Callable>().ok()?;
    hook.is_valid().then_some(hook)
}

fn number(table: &VarDictionary, key: &str) -> f64 {
    table
        .get(key)
        .and_then(|n| n.try_to_relaxed().ok())
        .unwrap_or_default()
}

/// The manager's `push_player`.
fn push(manager: &Gd<Object>, player: &Gd<Node3D>, dv: Vector3, ev: &Variant, k: &Keys) {
    let mut player = player.clone();
    if let Some(hook) = hook(manager, &k.player_push_fn) {
        hook.call(&[player.to_variant(), dv.to_variant(), ev.clone()]);
    } else if player.has_method(&k.apply_external_velocity) {
        player.call(&k.apply_external_velocity, &[dv.to_variant()]);
    } else if player.has_method(&k.apply_disaster_push) {
        player.call(&k.apply_disaster_push, &[dv.to_variant()]);
    } else if let Ok(mut body) = player.try_cast::<CharacterBody3D>() {
        let velocity = body.get_velocity();
        body.set_velocity(velocity + dv);
    }
}

/// The manager's `damage`.
fn hurt(
    manager: &Gd<Object>,
    target: &Gd<Object>,
    amount: f64,
    at: Vector3,
    ev: &Variant,
    k: &Keys,
) {
    if amount <= 0.0 {
        return;
    }
    let mut target = target.clone();
    if let Some(hook) = hook(manager, &k.damage_fn) {
        hook.call(&[
            target.to_variant(),
            amount.to_variant(),
            at.to_variant(),
            ev.clone(),
        ]);
    } else if target.has_method(&k.apply_disaster_damage) {
        target.call(
            &k.apply_disaster_damage,
            &[amount.to_variant(), at.to_variant()],
        );
    } else if target.has_method(&k.take_damage) {
        target.call(&k.take_damage, &[amount.to_variant()]);
    }
}

/// The bodies and players of one tick, gathered when an event first asks for them.
struct Tick<'a> {
    this: Gd<GSSimDisasters>,
    manager: Gd<Object>,
    own: u32,
    bodies: Option<Vec<(Gd<RigidBody3D>, Vec3)>>,
    players: Option<Vec<Gd<Node3D>>>,
    k: &'a Keys,
}

impl<'a> Tick<'a> {
    fn new(this: &Gd<GSSimDisasters>, manager: &Gd<Object>, k: &'a Keys) -> Self {
        Self {
            this: this.clone(),
            manager: manager.clone(),
            own: MANAGER.own(manager),
            bodies: None,
            players: None,
            k,
        }
    }

    fn value(&mut self, key: &str, fallback: f64) -> f64 {
        director::amount(&mut self.manager, key, fallback)
    }

    /// Searches the world for the bodies a disaster may move.
    fn scan(&mut self) -> Vec<InstanceId> {
        let k = self.k;
        let Ok(node) = self.manager.clone().try_cast::<Node>() else {
            return Vec::new();
        };
        if !node.is_inside_tree() {
            return Vec::new();
        }
        let grouped: Array<Gd<RigidBody3D>> = node
            .get_tree()
            .get_nodes_in_group(&k.body_group)
            .iter_shared()
            .filter_map(|n| n.try_cast().ok())
            .collect();
        let every = held::<Object>(&self.manager, &k.config).is_some()
            && director::switch(&mut self.manager, "affect_all_bodies", true);
        let host = every
            .then(|| self.manager.call(&k.world_node, &[]))
            .and_then(|host| host.try_to::<Gd<Node>>().ok());
        let found: Vec<Gd<RigidBody3D>> = match host {
            Some(host) if self.own & OWN_COLLECT != 0 => {
                let args = [host.to_variant(), grouped.to_variant()];
                self.manager.call(&k._collect_bodies, &args);
                grouped.iter_shared().collect()
            }
            Some(host) => under(&host, &grouped.upcast_any_array()),
            None => grouped.iter_shared().collect(),
        };
        let this = self.this.bind();
        found
            .iter()
            .filter(|b| this.loose(b))
            .map(|b| b.instance_id())
            .collect()
    }

    /// The manager's own `bodies`.
    fn stock_bodies(&mut self) -> Vec<Gd<RigidBody3D>> {
        if let Some(hook) = hook(&self.manager, &self.k.bodies_fn) {
            return rigid(&hook.call(&[]));
        }
        if self.this.bind().age >= BODY_REFRESH {
            let known = self.scan();
            let mut this = self.this.bind_mut();
            this.age = 0.0;
            this.known = known;
        }
        let this = self.this.bind();
        this.known
            .iter()
            .filter_map(|id| Gd::<RigidBody3D>::try_from_instance_id(*id).ok())
            .filter(|b| b.is_inside_tree())
            .collect()
    }

    /// Every body with where it is. Put back with [`Self::keep`].
    fn take_bodies(&mut self) -> Vec<(Gd<RigidBody3D>, Vec3)> {
        if let Some(bodies) = self.bodies.take() {
            return bodies;
        }
        let bodies = if self.own & OWN_BODIES != 0 {
            rigid(&self.manager.call(&self.k.bodies, &[]))
        } else {
            self.stock_bodies()
        };
        let placed = |b: Gd<RigidBody3D>| {
            let at = v(b.get_global_position());
            (b, at)
        };
        bodies.into_iter().map(placed).collect()
    }

    fn take_players(&mut self) -> Vec<Gd<Node3D>> {
        if let Some(players) = self.players.take() {
            return players;
        }
        if self.own & OWN_PLAYERS != 0 {
            return nodes(&self.manager.call(&self.k.players, &[]));
        }
        self.stock_players()
    }

    /// The manager's own `players`.
    fn stock_players(&self) -> Vec<Gd<Node3D>> {
        if let Some(hook) = hook(&self.manager, &self.k.players_fn) {
            return nodes(&hook.call(&[]));
        }
        let Ok(node) = self.manager.clone().try_cast::<Node>() else {
            return Vec::new();
        };
        if !node.is_inside_tree() {
            return Vec::new();
        }
        let grouped = node.get_tree().get_nodes_in_group(&self.k.player_group);
        grouped
            .iter_shared()
            .filter_map(|n| n.try_cast().ok())
            .collect()
    }

    /// The impulse `of` answers, given to each body.
    fn each_body(&mut self, mut of: impl FnMut(&Gd<RigidBody3D>, Vec3) -> Option<Vec3>) {
        let mut bodies = self.take_bodies();
        for (body, at) in &mut bodies {
            if body.is_instance_valid()
                && let Some(impulse) = of(body, *at)
            {
                self.give(body, impulse, *at, *at);
            }
        }
        self.bodies = Some(bodies);
    }

    /// The manager's `impulse_body`: an impulse on a body at `at`, applied at the point `on`.
    fn give(&mut self, body: &mut Gd<RigidBody3D>, impulse: Vec3, at: Vec3, on: Vec3) {
        if self.own & OWN_IMPULSE != 0 {
            let args = [
                body.to_variant(),
                out(impulse).to_variant(),
                out(on).to_variant(),
            ];
            self.manager.call(&self.k.impulse_body, &args);
        } else {
            self.this.bind_mut().give(body, impulse, on - at);
        }
    }

    /// The push `of` answers, given to each player.
    fn each_player(&mut self, ev: &Event, mut of: impl FnMut(Vector3) -> Option<Vec3>) {
        let players = self.take_players();
        for player in &players {
            if player.is_instance_valid()
                && let Some(dv) = of(player.get_global_position())
            {
                self.push(player, out(dv), ev);
            }
        }
        self.players = Some(players);
    }

    fn push(&mut self, player: &Gd<Node3D>, dv: Vector3, ev: &Event) {
        let ev = ev.node.to_variant();
        if self.own & OWN_PUSH != 0 {
            let args = [player.to_variant(), dv.to_variant(), ev];
            self.manager.call(&self.k.push_player, &args);
        } else {
            push(&self.manager, player, dv, &ev, self.k);
        }
    }

    fn hurt(&mut self, target: &Gd<Object>, amount: f64, at: Vector3, ev: &Event) {
        let ev = ev.node.to_variant();
        if self.own & OWN_DAMAGE != 0 {
            let args = [
                target.to_variant(),
                amount.to_variant(),
                at.to_variant(),
                ev,
            ];
            self.manager.call(&self.k.damage, &args);
        } else {
            hurt(&self.manager, target, amount, at, &ev, self.k);
        }
    }

    /// One tick of an event's kind.
    fn run(&mut self, kind: &mut Gd<Object>, ev: &Event, state: &Variant, delta: f64) {
        let (which, own) = kind_of(kind);
        if own & TICK != 0 {
            let args = [
                ev.node.to_variant(),
                delta.to_variant(),
                self.manager.to_variant(),
            ];
            kind.call(&self.k.server_tick, &args);
            return;
        }
        let state = any_dict::element(state);
        match which {
            Which::Wind => self.wind(kind, own & WIND != 0, ev, delta),
            Which::Tornado => self.tornado(ev, state, delta),
            Which::Earthquake => self.quake(kind, own & FALLOFF != 0, ev, state, delta),
            Which::Thunderstorm => self.storm(kind, ev, state, delta),
            Which::Other => {}
        }
    }

    fn wind(&mut self, kind: &Gd<Object>, own: bool, ev: &Event, delta: f64) {
        let gain = self.value("wind_push", 0.35);
        let cap = self.value("wind_max_accel", 3.0);
        let wind = ev.wind(gain, cap);
        let mut kind = kind.clone();
        let k = self.k;
        let mut air = |at: Vec3| {
            if !own {
                return wind.at(at);
            }
            let args = [ev.node.to_variant(), out(at).to_variant()];
            v(kind
                .call(&k.wind_at, &args)
                .try_to::<Vector3>()
                .unwrap_or_default())
        };
        let this = self.this.clone();
        self.each_body(|body, at| {
            let air = air(at);
            (air != Vec3::default()).then(|| {
                let velocity = v(body.get_linear_velocity());
                let share = this.bind().share(body);
                wind.impulse(air, velocity, f64::from(body.get_mass()), share, delta)
            })
        });
        self.each_player(ev, |at| {
            let air = air(v(at));
            (air != Vec3::default()).then(|| Wind::shove(air, delta))
        });
    }

    fn tornado(&mut self, ev: &Event, mut state: VarDictionary, delta: f64) {
        let clock = number(&state, "hurt_clock") + delta;
        let hurts = clock >= HURT_INTERVAL;
        state.set("hurt_clock", if hurts { 0.0 } else { clock });
        let strength = self.value("tornado_player_strength", 1.0);
        let lift = self.value("tornado_player_lift", 1.8);
        let funnel = ev.funnel(strength, lift);
        self.each_body(|body, at| {
            let flow = funnel.flow(at);
            let taken = flow != Vec3::default()
                && f64::from(body.get_linear_velocity().length()) <= funnel.speed_cap;
            taken.then(|| flow.scale(f64::from(body.get_mass())).scale(delta))
        });
        self.each_player(ev, |at| {
            let flow = funnel.flow(v(at));
            (flow != Vec3::default()).then(|| funnel.shove(flow, delta))
        });
        if !hurts {
            return;
        }
        let amount =
            self.value("tornado_damage", 12.0) * ev.intensity * HURT_INTERVAL * funnel.envelope;
        let (centre, core) = (out(funnel.centre), ev.core());
        let players = self.take_players();
        for player in &players {
            if player.is_instance_valid() {
                let at = player.get_global_position();
                if flat(at, centre) < core && funnel.flow(v(at)) != Vec3::default() {
                    self.hurt(&player.clone().upcast(), amount, at, ev);
                }
            }
        }
        self.players = Some(players);
    }

    fn quake(
        &mut self,
        kind: &Gd<Object>,
        own: bool,
        ev: &Event,
        mut state: VarDictionary,
        delta: f64,
    ) {
        let clock = number(&state, "clock") + delta;
        let due = clock >= JOLT_INTERVAL;
        state.set("clock", if due { 0.0 } else { clock });
        let rng = state
            .get("rng")
            .and_then(|r| r.try_to::<Gd<RandomNumberGenerator>>().ok());
        let (true, Some(mut rng)) = (due, rng) else {
            return;
        };
        let quake = ev.quake();
        let mut kind = kind.clone();
        let k = self.k;
        let mut falloff = |at: Vec3| {
            if !own {
                return quake.falloff(at);
            }
            let args = [ev.node.to_variant(), out(at).to_variant()];
            kind.call(&k._falloff, &args)
                .try_to_relaxed::<f64>()
                .unwrap_or_default()
        };
        self.each_body(|body, at| {
            let near = falloff(at);
            (near > 0.0).then(|| {
                quake.kick(near, f64::from(body.get_mass()), |lo, hi| {
                    rng.randf_range(lo, hi)
                })
            })
        });
        self.each_player(ev, |at| {
            let near = falloff(v(at));
            (near > 0.0).then(|| quake.stumble(near, |lo, hi| rng.randf_range(lo, hi)))
        });
    }

    /// Charges the storm and brings down each strike that falls due.
    fn storm(&mut self, kind: &mut Gd<Object>, ev: &Event, mut state: VarDictionary, delta: f64) {
        let mut charge =
            number(&state, "charge") + STRIKE_RATE * ev.intensity * ev.envelope() * delta;
        state.set("charge", charge);
        while charge >= 1.0 {
            charge -= 1.0;
            state.set("charge", charge);
            if STORM.own(kind) & OWN_STRIKE != 0 {
                let args = [ev.node.to_variant(), self.manager.to_variant()];
                kind.call(&self.k.strike, &args);
            } else {
                self.strike(kind, ev, state.clone(), None);
            }
        }
    }

    /// `GSDisasterThunderstorm.strike`: one bolt at `aim`, or where the storm would draw it. Answers where it landed.
    fn strike(
        &mut self,
        kind: &mut Gd<Object>,
        ev: &Event,
        mut state: VarDictionary,
        aim: Option<Vector3>,
    ) -> Vector3 {
        let k = self.k;
        let mut rng = state
            .get("rng")
            .and_then(|r| r.try_to::<Gd<RandomNumberGenerator>>().ok())
            .unwrap_or_else(|| stream(ev.seed, 11));
        let aim = aim.unwrap_or_else(|| {
            if STORM.own(kind) & OWN_AIM == 0 {
                return self.aim_point(ev, &mut rng);
            }
            let args = [
                ev.node.to_variant(),
                self.manager.to_variant(),
                rng.to_variant(),
            ];
            kind.call(&k.aim_point, &args).try_to().unwrap_or_default()
        });
        let ray = [
            (aim + Vector3::UP * 80.0).to_variant(),
            (aim + Vector3::DOWN * 60.0).to_variant(),
        ];
        let hit = any_dict::element(&self.manager.call(&k.raycast, &ray));
        let at = hit
            .get("position")
            .and_then(|p| p.try_to::<Vector3>().ok())
            .unwrap_or_else(|| Vector3::new(aim.x, ev.origin.y, aim.z));
        let collider = hit
            .get("collider")
            .and_then(|c| c.try_to::<Gd<Object>>().ok());
        let struck = collider.as_ref().map(Gd::instance_id);

        let amount = self.value("lightning_damage", 30.0) * ev.intensity;
        if let Some(target) = &collider {
            self.hurt(target, amount, at, ev);
        }
        let players = self.take_players();
        for player in &players {
            if !player.is_instance_valid() {
                continue;
            }
            let from = player.get_global_position();
            let d = f64::from(from.distance_to(at));
            if d <= HIT_RADIUS && Some(player.instance_id()) != struck {
                let near = amount * (1.0 - d / (HIT_RADIUS * 1.5));
                self.hurt(&player.clone().upcast(), near, at, ev);
            }
            if d <= BLAST_RADIUS && player.is_instance_valid() {
                let away = out(v(from - at).normalized());
                let force = 7.0 * ev.intensity * (1.0 - d / BLAST_RADIUS);
                self.push(player, (away + Vector3::UP * 0.6) * force as f32, ev);
            }
        }
        self.players = Some(players);
        self.throw(at, BLAST_RADIUS, ev.intensity);

        state.set("target", &collider.to_variant());
        let message = vdict! {
            "t" => "strike",
            "p" => &varray![f64::from(at.x), f64::from(at.y), f64::from(at.z)],
            "n" => i64::from(rng.randi()),
        };
        let args = [ev.node.to_variant(), message.to_variant()];
        self.manager.call(&k.broadcast, &args);
        state.remove("target");
        at
    }

    /// `GSDisasterThunderstorm._aim_point`: half the bolts go near a player or a body inside the area.
    fn aim_point(&mut self, ev: &Event, rng: &mut Gd<RandomNumberGenerator>) -> Vector3 {
        if f64::from(rng.randf()) < AIMED_SHARE {
            let players = self.take_players();
            let bodies = self.take_bodies();
            let near = |at: &Vector3| flat(ev.origin, *at) <= ev.radius;
            let targets: Vec<Vector3> = players
                .iter()
                .filter(|p| p.is_instance_valid())
                .map(|p| p.get_global_position())
                .chain(bodies.iter().map(|(_, at)| out(*at)))
                .filter(near)
                .collect();
            self.players = Some(players);
            self.bodies = Some(bodies);
            if !targets.is_empty() {
                let at = targets[rng.randi() as usize % targets.len()];
                let x = rng.randf_range(-4.0, 4.0);
                let z = rng.randf_range(-4.0, 4.0);
                return at + Vector3::new(x, 0.0, z);
            }
        }
        let angle = f64::from(rng.randf()) * TAU;
        let r = f64::from(rng.randf()).sqrt() * ev.radius;
        ev.origin + Vector3::new((angle.cos() * r) as f32, 0.0, (angle.sin() * r) as f32)
    }

    /// The manager's `blast_bodies`.
    fn throw(&mut self, strike: Vector3, reach: f64, intensity: f64) {
        if self.own & OWN_BLAST != 0 {
            let args = [
                strike.to_variant(),
                reach.to_variant(),
                intensity.to_variant(),
            ];
            self.manager.call(&self.k.blast_bodies, &args);
            return;
        }
        self.blast(strike, reach, intensity);
    }

    fn blast(&mut self, strike: Vector3, reach: f64, intensity: f64) {
        let strike = v(strike);
        let mut bodies = self.take_bodies();
        for (body, at) in &mut bodies {
            if !body.is_instance_valid() {
                continue;
            }
            let mass = f64::from(body.get_mass());
            if let Some(impulse) = blast(strike, reach, intensity, *at, mass) {
                self.give(body, impulse, *at, strike);
            }
        }
        self.bodies = Some(bodies);
    }
}

fn nodes(list: &Variant) -> Vec<Gd<Node3D>> {
    list.try_to::<AnyArray>()
        .map(|list| list.iter_shared().filter_map(|p| p.try_to().ok()).collect())
        .unwrap_or_default()
}

fn rigid(list: &Variant) -> Vec<Gd<RigidBody3D>> {
    list.try_to::<AnyArray>()
        .map(|list| list.iter_shared().filter_map(|b| b.try_to().ok()).collect())
        .unwrap_or_default()
}

#[godot_api(secondary)]
impl GSSimDisasters {
    /// `GSDisasterManager.step`: ages every event, runs its kind where the manager has authority, draws its view and ends
    /// it when it is over.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, mut manager: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimDisasters.step");
        {
            let mut me = this.bind_mut();
            me.age += delta;
            for pulse in &mut me.pulses {
                pulse.2 += delta;
            }
            me.pulses.retain(|pulse| pulse.2 < PULSE_TIME);
        }
        KEYS.with(|k| {
            let running = events(&manager, k);
            if running.is_empty() {
                return;
            }
            let authority: bool = read(&manager, &k.authority);
            let kinds = table(&manager, &k._kinds);
            let mut tick = Tick::new(&this, &manager, k);
            for mut node in running {
                let elapsed = read::<f64>(&node, &k.elapsed) + delta;
                write(&mut node, &k.elapsed, elapsed);
                let ev = Event::read(&node);
                let id = node.get(&k.id);
                if authority
                    && ev.elapsed < ev.duration
                    && let Some(mut kind) = find(&kinds, &node.get(&k.kind))
                {
                    let state = table(&manager, &k._state).get(&id).unwrap_or_default();
                    tick.run(&mut kind, &ev, &state, delta);
                }
                // A tick may have changed the record or the views.
                let ev = Event::read(&node);
                if let Some(mut view) = find(&table(&manager, &k._views), &id) {
                    if views::draws(&view) {
                        let age = read::<f64>(&view, &k._age) + delta;
                        write(&mut view, &k._age, age);
                        views::draw(&mut view, &ev, delta);
                    } else {
                        view.call(&k.refresh, &[delta.to_variant()]);
                    }
                }
                let ev = Event::read(&node);
                if ev.elapsed >= ev.duration {
                    manager.call(&k._end, &[node.to_variant()]);
                }
            }
        });
    }

    /// `GSDisasterManager.bodies`.
    #[func(gd_self)]
    fn bodies(this: Gd<Self>, manager: Gd<Object>) -> Array<Gd<RigidBody3D>> {
        crate::calls::hit("GSSimDisasters.bodies");
        KEYS.with(|k| {
            let bodies = Tick::new(&this, &manager, k).stock_bodies();
            bodies.into_iter().collect()
        })
    }

    /// Lightning at `strike` throws every body within `reach`.
    #[func(gd_self)]
    fn blast(this: Gd<Self>, manager: Gd<Object>, strike: Vector3, reach: f64, intensity: f64) {
        crate::calls::hit("GSSimDisasters.blast");
        KEYS.with(|k| {
            Tick::new(&this, &manager, k).blast(strike, reach, intensity);
        });
    }

    /// `GSDisasterManager.players`.
    #[func(gd_self)]
    fn players(this: Gd<Self>, manager: Gd<Object>) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimDisasters.players");
        KEYS.with(|k| {
            let players = Tick::new(&this, &manager, k).stock_players();
            players.into_iter().collect()
        })
    }

    /// `GSDisasterThunderstorm.strike`, for a game that calls lightning on cue: `aim` is a Vector3, or null to draw one.
    #[func(gd_self)]
    fn strike(
        this: Gd<Self>,
        manager: Gd<Object>,
        mut kind: Gd<Object>,
        ev: Gd<Object>,
        aim: Variant,
    ) -> Vector3 {
        crate::calls::hit("GSSimDisasters.strike");
        KEYS.with(|k| {
            let state = table(&manager, &k._state).get(&ev.get(&k.id));
            let state = any_dict::element(&state.unwrap_or_default());
            let ev = Event::read(&ev);
            Tick::new(&this, &manager, k).strike(&mut kind, &ev, state, aim.try_to().ok())
        })
    }

    /// `GSDisasterManager.push_player`.
    #[func(gd_self)]
    fn push_player(
        _this: Gd<Self>,
        manager: Gd<Object>,
        player: Gd<Node3D>,
        dv: Vector3,
        ev: Variant,
    ) {
        crate::calls::hit("GSSimDisasters.push_player");
        KEYS.with(|k| push(&manager, &player, dv, &ev, k));
    }

    /// `GSDisasterManager.damage`.
    #[func(gd_self)]
    fn damage(
        _this: Gd<Self>,
        manager: Gd<Object>,
        target: Gd<Object>,
        amount: f64,
        at: Vector3,
        ev: Variant,
    ) {
        crate::calls::hit("GSSimDisasters.damage");
        KEYS.with(|k| hurt(&manager, &target, amount, at, &ev, k));
    }

    /// `GSDisasterManager.shake_at`: the strongest event or pulse at a point, 0 to 1.
    #[func(gd_self)]
    pub(crate) fn shake_at(this: Gd<Self>, manager: Gd<Object>, at: Vector3) -> f64 {
        crate::calls::hit("GSSimDisasters.shake_at");
        let mut best = 0.0_f64;
        KEYS.with(|k| {
            let kinds = table(&manager, &k._kinds);
            for node in events(&manager, k) {
                if let Some(mut kind) = find(&kinds, &node.get(&k.kind)) {
                    best = best.max(shake(&mut kind, &Event::read(&node), at));
                }
            }
        });
        for (from, amount, age) in &this.bind().pulses {
            let near = unit(1.0 - f64::from(at.distance_to(*from)) / 150.0);
            best = best.max(amount * near * unit(1.0 - age / PULSE_TIME));
        }
        unit(best)
    }

    /// `GSDisasterManager.wind_at`: the wind at a point, summed over every event that blows.
    #[func(gd_self)]
    fn wind_at(_this: Gd<Self>, manager: Gd<Object>, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimDisasters.wind_at");
        KEYS.with(|k| {
            let kinds = table(&manager, &k._kinds);
            let mut sum = Vector3::ZERO;
            for node in events(&manager, k) {
                if let Some(mut kind) = find(&kinds, &node.get(&k.kind)) {
                    sum += wind_of(&mut kind, &Event::read(&node), at);
                }
            }
            sum
        })
    }
}
