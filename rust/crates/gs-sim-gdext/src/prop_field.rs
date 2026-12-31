//! [`GSSimPropField`]: a map's physics props over [`gs_sim_props`]. The engine solves the bodies; this holds everything
//! else that happens to them in a tick, and is the only one that touches them. A prop's index is its row in the map's list.
//!
//! A server calls `step` a tick and sends what `pack` and `pack_events` give; a client says `follow` first, hands what
//! arrives to `receive` and calls `play` a frame. Both read `events`.

#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
mod crowd;
mod space;
pub(crate) mod transport;

use self::space::Look;
use crate::ribbons::v;
use crate::stir::{Stir, tell};
use godot::classes::rigid_body_3d::FreezeMode;
use godot::classes::{INode, RigidBody3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_props::glide::Glide;
use gs_sim_props::net::{News, Sender, State};
use gs_sim_props::{Def, Event, Explode, Field, Motion, Order, Person, What};

/// A blast starts this far above where the prop lay, so the floor does not hide it.
const LIFT: f32 = 0.15;

fn gv(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

fn axes(turn: Basis) -> [Vec3; 3] {
    [turn.col_a(), turn.col_b(), turn.col_c()].map(|a| v(a.normalized_or_zero()))
}

fn number(from: &VarDictionary, key: &str) -> Option<f64> {
    from.get(key)?.try_to_relaxed::<f64>().ok()
}

fn set(slot: &mut f64, from: &VarDictionary, key: &str) {
    if let Some(value) = number(from, key) {
        *slot = value;
    }
}

struct Row {
    body: Gd<RigidBody3D>,
    home: Transform3D,
    layer: u32,
    mask: u32,
    turn: Quaternion,
    hidden: bool,
    /// A client drew it burning.
    burning: bool,
    /// The field touched the body, so it may be awake: read it on the next tick.
    nudged: bool,
    /// Its motion is newer than its state for the wire.
    fresh: bool,
    /// The world woke it.
    stir: Stir,
    /// The field's step ([`GSSimPropField::ticks`]) it was added after.
    born: usize,
    /// Pushes, impulse and offset, that wait for the engine's first step of the body.
    held: Vec<(Vec3, Vec3)>,
    /// A client's copy: the last `play` that drew it, and whether it moved then.
    drawn: (usize, bool),
}

/// A sleeping body is read when it stirs, and every this many ticks in case a script woke it.
const ASLEEP_EVERY: usize = 16;

/// What a script hears; `Out` is a fire that ended with nothing more to it (a client's new round).
struct Told {
    what: &'static str,
    id: usize,
    at: Vec3,
    along: Vec3,
    by: i64,
    seed: u32,
}

fn name(what: What) -> &'static str {
    match what {
        What::Broke => "broke",
        What::Exploded => "exploded",
        What::Ignited => "ignited",
        What::Lost => "lost",
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropField {
    /// The layers a blast and the wind do not get through.
    #[var]
    #[init(val = 1)]
    walls: u32,
    field: Field,
    sender: Sender,
    glide: Glide,
    rows: Vec<Row>,
    motions: Vec<Motion>,
    people: Vec<Person>,
    /// The players and zombies told between two steps.
    #[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
    crowd: crowd::Crowd,
    states: Vec<State>,
    /// For the clients, and for this machine's script.
    news: Vec<News>,
    told: Vec<Told>,
    clock: f64,
    ticks: usize,
    client: bool,
    look: Look,
}

#[godot_api]
impl GSSimPropField {
    /// Sets the limits and the feel by name (see `Rules` in `gs-sim-props`), and `delay`, `gap` and `jump` of a client's
    /// copies. A name that is not there keeps its value.
    #[func]
    fn configure(&mut self, rules: VarDictionary) {
        crate::calls::hit("GSSimPropField.configure");
        let r = &mut self.field.rules;
        set(&mut r.kill_y, &rules, "kill_y");
        set(&mut r.sleep_after, &rules, "sleep_after");
        set(&mut r.budget_speed, &rules, "budget_speed");
        set(&mut r.push_mass, &rules, "push_mass");
        set(&mut r.push_mass_max, &rules, "push_mass_max");
        set(&mut r.push_scale, &rules, "push_scale");
        set(&mut r.shot_push, &rules, "shot_push");
        set(&mut r.shot_speed_max, &rules, "shot_speed_max");
        set(&mut r.blast_speed_max, &rules, "blast_speed_max");
        set(&mut r.blast_lift, &rules, "blast_lift");
        set(&mut r.blast_damage, &rules, "blast_damage");
        set(&mut r.ignite_share, &rules, "ignite_share");
        set(&mut r.burn_time, &rules, "burn_time");
        set(&mut r.chain_min, &rules, "chain_min");
        set(&mut r.chain_max, &rules, "chain_max");
        set(&mut r.impact_min, &rules, "impact_min");
        set(&mut r.impact_damage, &rules, "impact_damage");
        set(&mut r.wind_scale, &rules, "wind_scale");
        set(&mut r.wind_wake, &rules, "wind_wake");
        set(&mut r.shelter_every, &rules, "shelter_every");
        if let Some(n) = number(&rules, "awake_max") {
            r.awake_max = n.max(0.0) as usize;
        }
        if let Some(n) = number(&rules, "shelter_checks") {
            r.shelter_checks = n.max(0.0) as usize;
        }
        set(&mut self.glide.delay, &rules, "delay");
        set(&mut self.glide.gap, &rules, "gap");
        set(&mut self.glide.jump, &rules, "jump");
    }

    /// Takes a body that is in the tree where the map has it; its index. `def` holds `mass`, `health`, `frozen`,
    /// `half` (its half size, a Vector3) and `explode {damage, radius, force}`. A client calls [method follow] before.
    #[func]
    fn add(&mut self, mut body: Gd<RigidBody3D>, def: VarDictionary) -> i64 {
        crate::calls::hit("GSSimPropField.add");
        let mut row = Def::default();
        set(&mut row.mass, &def, "mass");
        set(&mut row.health, &def, "health");
        if let Some(half) = def.get("half").and_then(|h| h.try_to::<Vector3>().ok()) {
            row.half = v(half);
        }
        row.frozen = def.get("frozen").is_some_and(|f| f.booleanize());
        row.explode = def
            .get("explode")
            .and_then(|e| e.try_to::<VarDictionary>().ok())
            .map(|e| Explode {
                damage: number(&e, "damage").unwrap_or(150.0),
                radius: number(&e, "radius").unwrap_or(6.0),
                force: number(&e, "force").unwrap_or(12.0),
            });
        let home = body.get_global_transform();
        let turn = home.basis.get_quaternion();
        let state = state_of(v(home.origin), turn, false, false);
        self.sender.add(state);
        self.glide.add(state);
        self.states.push(state);
        self.motions.push(Motion {
            at: v(home.origin),
            axes: axes(home.basis),
            asleep: true,
            ..Motion::default()
        });
        body.set_mass(row.mass.max(0.1) as f32);
        if self.client {
            body.set_freeze_mode(FreezeMode::KINEMATIC);
            body.set_freeze_enabled(true);
        } else {
            body.set_freeze_enabled(row.frozen);
            body.set_sleeping(true);
        }
        self.rows.push(Row {
            home,
            layer: body.get_collision_layer(),
            mask: body.get_collision_mask(),
            turn,
            hidden: false,
            burning: false,
            nudged: true,
            fresh: true,
            stir: Stir::of(&body),
            born: self.ticks,
            held: Vec::new(),
            drawn: (0, false),
            body,
        });
        let id = self.field.add(row);
        self.field.seen(id, self.motions[id]);
        id as i64
    }

    /// This machine only draws what a server sends: the bodies added from now on are moved, not solved.
    #[func]
    fn follow(&mut self) {
        crate::calls::hit("GSSimPropField.follow");
        self.client = true;
    }

    /// One tick of a server. People are rows of feet, velocity, radius and height (one radius or height is
    /// everybody's); `wind` is m/s. Returns how many [method events] wait.
    #[func]
    fn step(
        &mut self,
        delta: f64,
        feet: PackedVector3Array,
        velocities: PackedVector3Array,
        radii: PackedFloat64Array,
        heights: PackedFloat64Array,
        wind: Vector3,
    ) -> i64 {
        crate::calls::hit("GSSimPropField.step");
        if self.client || self.rows.is_empty() {
            return 0;
        }
        self.clock += delta;
        self.people.clear();
        let one = |all: &PackedFloat64Array, i: usize, or: f64| {
            all.get(i)
                .or_else(|| all.as_slice().last().copied())
                .unwrap_or(or)
        };
        for (i, &at) in feet.as_slice().iter().enumerate() {
            self.people.push(Person {
                feet: v(at),
                velocity: v(velocities.get(i).unwrap_or(Vector3::ZERO)),
                radius: one(&radii, i, 0.4),
                height: one(&heights, i, 1.8),
            });
        }
        #[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
        self.people.append(&mut self.crowd.people);
        self.read_bodies();
        self.let_go_held();
        let (rows, look, walls) = (&self.rows, &mut self.look, self.walls);
        self.field
            .step(delta, &self.motions, &self.people, v(wind), |id, at| {
                look.open(&rows[id].body, gv(at), wind, walls)
            });
        self.carry_out();
        self.told.len() as i64
    }

    /// A shot that hit prop `id`. False when it is not there any more.
    #[func]
    fn shot(&mut self, id: i64, point: Vector3, direction: Vector3, damage: f64, by: i64) -> bool {
        crate::calls::hit("GSSimPropField.shot");
        let Some(id) = self.mine(id) else {
            return false;
        };
        let hit = self.field.shot(id, v(point), v(direction), damage, by);
        self.carry_out();
        hit
    }

    /// Damage with no push (a knife, a fire).
    #[func]
    fn hurt(&mut self, id: i64, damage: f64, by: i64) {
        crate::calls::hit("GSSimPropField.hurt");
        if let Some(id) = self.mine(id) {
            self.field.let_go(id);
            self.field.hurt(id, damage, by);
            self.carry_out();
        }
    }

    /// An impulse (N s) at an offset from the prop's middle.
    #[func]
    fn push(&mut self, id: i64, impulse: Vector3, offset: Vector3) {
        crate::calls::hit("GSSimPropField.push");
        if let Some(id) = self.mine(id) {
            self.field.push(id, v(impulse), v(offset));
            self.carry_out();
        }
    }

    /// Sets an explosive prop burning; it blows up after `seconds` (0: after about the rules' time).
    #[func]
    fn ignite(&mut self, id: i64, by: i64, seconds: f64) {
        crate::calls::hit("GSSimPropField.ignite");
        if let Some(id) = self.mine(id) {
            self.field.ignite(id, by, seconds);
            self.carry_out();
        }
    }

    /// A blast of the game's own (a grenade): pushes, damages and sets off what it can see. The props' own blasts are
    /// done here already.
    #[func]
    pub(crate) fn blast(&mut self, at: Vector3, radius: f64, damage: f64, force: f64, by: i64) {
        crate::calls::hit("GSSimPropField.blast");
        if self.client {
            return;
        }
        let blast = Explode {
            damage,
            radius,
            force,
        };
        self.blow_up(v(at), blast, by);
        self.carry_out();
    }

    /// What happened since the last call, as `{what, id, at, along, by, seed}`: `broke`, `exploded`, `ignited`, `lost`,
    /// and on a client `out` for a fire that ended. `by` is 0 on a client.
    #[func]
    fn events(&mut self) -> Array<VarDictionary> {
        crate::calls::hit("GSSimPropField.events");
        self.told
            .drain(..)
            .map(|t| {
                vdict! {
                    "what" => &StringName::from(t.what),
                    "id" => t.id as i64,
                    "at" => gv(t.at),
                    "along" => gv(t.along),
                    "by" => t.by,
                    "seed" => i64::from(t.seed),
                }
            })
            .collect()
    }

    /// Everything back where the map has it.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimPropField.reset");
        self.told.clear();
        self.news.clear();
        if self.client {
            self.glide.reset();
            return;
        }
        self.field.reset();
        self.sender.reset();
        for (id, row) in self.rows.iter_mut().enumerate() {
            row.turn = row.home.basis.get_quaternion();
            (row.nudged, row.fresh) = (true, true);
            row.held.clear();
            self.motions[id] = Motion {
                at: v(row.home.origin),
                axes: axes(row.home.basis),
                asleep: true,
                ..Motion::default()
            };
            self.field.seen(id, self.motions[id]);
            if !row.body.is_instance_valid() {
                continue;
            }
            row.show(true);
            row.body.set_linear_velocity(Vector3::ZERO);
            row.body.set_angular_velocity(Vector3::ZERO);
            row.body.set_global_transform(row.home);
            row.body.set_freeze_enabled(self.field.is_frozen(id));
            row.body.set_sleeping(true);
            tell(&mut row.body);
        }
    }

    /// The props that moved since they were last packed, in at most about `max_bytes` (0: no limit); empty for none.
    /// It may be lost on the way.
    #[func]
    fn pack(&mut self, max_bytes: i64) -> PackedByteArray {
        crate::calls::hit("GSSimPropField.pack");
        let mut out = Vec::new();
        if !self.client {
            self.read_states();
            let most = max_bytes.max(0) as usize;
            self.sender.moves(self.time(), &self.states, most, &mut out);
        }
        PackedByteArray::from(out.as_slice())
    }

    /// Every prop that is not where the map has it, for somebody who joins.
    #[func]
    pub(crate) fn snapshot(&mut self) -> PackedByteArray {
        crate::calls::hit("GSSimPropField.snapshot");
        let mut out = Vec::new();
        if !self.client {
            self.read_states();
            self.sender.snapshot(self.time(), &self.states, &mut out);
        }
        PackedByteArray::from(out.as_slice())
    }

    /// What happened since the last call, for every client; empty for nothing. It has to arrive.
    #[func]
    fn pack_events(&mut self) -> PackedByteArray {
        crate::calls::hit("GSSimPropField.pack_events");
        let mut out = Vec::new();
        if !self.news.is_empty() {
            self.sender.events(self.time(), &self.news, &mut out);
            self.news.clear();
        }
        PackedByteArray::from(out.as_slice())
    }

    /// A client takes any of the three packets. Returns how many [method events] wait, or -1 for a bad or an old one.
    #[func]
    fn receive(&mut self, bytes: PackedByteArray) -> i64 {
        crate::calls::hit("GSSimPropField.receive");
        if !self.client {
            return -1;
        }
        self.news.clear();
        if !self.glide.receive(bytes.as_slice(), &mut self.news) {
            return -1;
        }
        for n in self.news.drain(..) {
            // A fire is told from its prop's state, which a joiner gets too.
            if n.what != What::Ignited {
                self.told.push(Told {
                    what: name(n.what),
                    id: n.id,
                    at: n.at,
                    along: n.along,
                    by: 0,
                    seed: n.seed,
                });
            }
        }
        self.told.len() as i64
    }

    /// One frame of a client: puts the props that move where they are now. Returns how many [method events] wait.
    #[func]
    fn play(&mut self, delta: f64) -> i64 {
        crate::calls::hit("GSSimPropField.play");
        self.ticks = self.ticks.wrapping_add(1);
        let ticks = self.ticks;
        let (rows, told) = (&mut self.rows, &mut self.told);
        self.glide.play(delta, |id, pose| {
            let Some(row) = rows.get_mut(id).filter(|r| r.body.is_instance_valid()) else {
                return;
            };
            let burning = pose.burning && !pose.gone;
            if burning != row.burning {
                row.burning = burning;
                told.push(Told {
                    what: if burning { name(What::Ignited) } else { "out" },
                    id,
                    at: pose.at,
                    along: Vec3::default(),
                    by: 0,
                    seed: 0,
                });
            }
            row.show(!pose.gone);
            if !pose.gone {
                let [x, y, z, w] = pose.turn;
                let turn = Quaternion::new(x as _, y as _, z as _, w as _);
                let at = Transform3D::new(Basis::from_quaternion(turn), gv(pose.at));
                let moved = at != row.body.get_global_transform();
                row.body.set_global_transform(at);
                if moved && row.drawn != (ticks.wrapping_sub(1), true) {
                    tell(&mut row.body);
                }
                row.drawn = (ticks, moved);
            }
        });
        self.told.len() as i64
    }

    /// The node, a child of a client's [param node] (a `GSPropPhysField`), that runs [`Self::play`] on every drawn frame and
    /// calls the script's `_tell` when something happened.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, node: Gd<Node>) -> Gd<Node> {
        crate::calls::hit("GSSimPropField.ticker");
        let mut ticker = GSSimPropFieldTicker::new_alloc();
        ticker.bind_mut().of = Some((this, node));
        ticker.upcast()
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimPropField.count");
        self.rows.len() as i64
    }

    /// How many moved in the last tick.
    #[func]
    fn awake(&self) -> i64 {
        crate::calls::hit("GSSimPropField.awake");
        self.field.awake() as i64
    }

    #[func]
    fn is_gone(&self, id: i64) -> bool {
        crate::calls::hit("GSSimPropField.is_gone");
        usize::try_from(id)
            .ok()
            .and_then(|id| self.rows.get(id))
            .is_none_or(|r| r.hidden)
    }

    #[func]
    fn is_burning(&self, id: i64) -> bool {
        crate::calls::hit("GSSimPropField.is_burning");
        let Ok(id) = usize::try_from(id) else {
            return false;
        };
        self.field.is_burning(id) || self.rows.get(id).is_some_and(|r| r.burning)
    }

    /// Health left (a server's; 0 for a prop that cannot break).
    #[func]
    fn health_of(&self, id: i64) -> f64 {
        crate::calls::hit("GSSimPropField.health_of");
        usize::try_from(id).map_or(0.0, |id| self.field.health(id).max(0.0))
    }
}

impl GSSimPropField {
    /// The row of `id` when a server may act on it.
    fn mine(&self, id: i64) -> Option<usize> {
        let id = usize::try_from(id).ok()?;
        (!self.client && !self.field.is_gone(id)).then_some(id)
    }

    fn time(&self) -> u32 {
        (self.clock * 1000.0) as u64 as u32
    }

    /// Where the bodies are; one that sleeps on is only asked now and then whether it does.
    fn read_bodies(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        for (id, row) in self.rows.iter_mut().enumerate() {
            if row.hidden || self.field.is_frozen(id) {
                continue;
            }
            let motion = &mut self.motions[id];
            let due = (id + self.ticks).is_multiple_of(ASLEEP_EVERY);
            let stirred = row.stir.take();
            if motion.asleep && !due && !row.nudged && !stirred {
                continue;
            }
            row.nudged = false;
            if !row.body.is_instance_valid() {
                continue;
            }
            let asleep = row.body.is_sleeping();
            if asleep && motion.asleep {
                continue;
            }
            let now = row.body.get_global_transform();
            row.turn = now.basis.get_quaternion();
            row.fresh = true;
            *motion = Motion {
                at: v(now.origin),
                axes: axes(now.basis),
                velocity: v(row.body.get_linear_velocity()),
                spin: v(row.body.get_angular_velocity()),
                asleep,
            };
        }
    }

    /// Gives the bodies the engine has stepped since the pushes that waited for it.
    fn let_go_held(&mut self) {
        for row in &mut self.rows {
            if row.held.is_empty() || row.is_new(self.ticks) || !row.body.is_instance_valid() {
                continue;
            }
            row.nudged = true;
            row.body.set_sleeping(false);
            for (impulse, offset) in std::mem::take(&mut row.held) {
                row.push(impulse, offset);
            }
        }
    }

    fn read_states(&mut self) {
        for (id, row) in self.rows.iter_mut().enumerate() {
            let (gone, burning) = (self.field.is_gone(id), self.field.is_burning(id));
            if row.fresh {
                row.fresh = false;
                self.states[id] = state_of(self.motions[id].at, row.turn, gone, burning);
            } else {
                self.states[id].flag(gone, burning);
            }
        }
    }

    /// Does what the field asks of the bodies, and keeps what happened. A prop that blew up pushes the others, and one
    /// that breaks of it is told of too.
    fn carry_out(&mut self) {
        while self.field.has_events() {
            let events: Vec<Event> = self.field.drain_events().collect();
            for e in events {
                self.told.push(Told {
                    what: name(e.what),
                    id: e.id,
                    at: e.at,
                    along: e.along,
                    by: e.by,
                    seed: e.seed,
                });
                self.news.push(News {
                    what: e.what,
                    id: e.id,
                    at: e.at,
                    along: e.along,
                    seed: e.seed,
                });
                let explode = self.field.def(e.id).and_then(|d| d.explode);
                if let (What::Exploded, Some(blast)) = (e.what, explode) {
                    self.blow_up(e.at, blast, e.by);
                }
            }
        }
        for order in self.field.drain_orders() {
            let (Order::Push { id, .. }
            | Order::Sleep(id)
            | Order::Wake(id)
            | Order::Thaw(id)
            | Order::Hide(id)) = order;
            let row = &mut self.rows[id];
            if !row.body.is_instance_valid() {
                continue;
            }
            row.nudged = true;
            match order {
                Order::Push {
                    impulse, offset, ..
                } if !row.hidden => {
                    row.body.set_sleeping(false);
                    if self.motions[id].asleep {
                        tell(&mut row.body);
                    }
                    if row.is_new(self.ticks) {
                        row.held.push((impulse, offset));
                    } else {
                        row.push(impulse, offset);
                    }
                }
                Order::Push { .. } => {}
                Order::Sleep(_) => row.body.set_sleeping(true),
                Order::Wake(_) => {
                    row.body.set_sleeping(false);
                    tell(&mut row.body);
                }
                Order::Thaw(_) => {
                    row.body.set_freeze_enabled(false);
                    row.body.set_sleeping(false);
                    tell(&mut row.body);
                }
                Order::Hide(_) => {
                    row.held.clear();
                    row.show(false);
                }
            }
        }
    }

    fn blow_up(&mut self, at: Vec3, blast: Explode, by: i64) {
        let from = gv(at) + Vector3::UP * LIFT;
        let mut near = Vec::new();
        self.field.in_reach(at, blast.radius, &mut near);
        for id in near {
            let body = &self.rows[id].body;
            if body.is_instance_valid()
                && self
                    .look
                    .sees(body, from, gv(self.motions[id].at), self.walls)
            {
                self.field.blast(id, at, blast, by);
            }
        }
    }
}

impl Row {
    /// Whether the engine may not have stepped the body yet. It takes a body's mass and inertia up in a step, and until
    /// then solves it as 1 kg: a push then throws a 400 kg prop off 400 times too fast. The field's step runs before
    /// the engine's, so the second one after `add` is the first that is sure to follow one.
    fn is_new(&self, ticks: usize) -> bool {
        ticks.wrapping_sub(self.born) < 2
    }

    fn push(&mut self, impulse: Vec3, offset: Vec3) {
        self.body
            .apply_impulse_ex(gv(impulse))
            .position(gv(offset))
            .done();
    }

    /// On or off: a hidden prop has no layer, so neither the engine nor the trace mirror finds it.
    fn show(&mut self, on: bool) {
        if self.hidden != on {
            return;
        }
        self.hidden = !on;
        self.body.set_visible(on);
        self.body
            .set_collision_layer(if on { self.layer } else { 0 });
        self.body.set_collision_mask(if on { self.mask } else { 0 });
        if !on {
            self.body.set_freeze_enabled(true);
        }
        tell(&mut self.body);
    }
}

fn state_of(at: Vec3, turn: Quaternion, gone: bool, burning: bool) -> State {
    let turn = [turn.x as _, turn.y as _, turn.z as _, turn.w as _];
    State::new(at, turn, gone, burning)
}

/// `GSSimPropFieldTicker`: plays a client's physics props on every drawn frame.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimPropFieldTicker {
    of: Option<(Gd<GSSimPropField>, Gd<Node>)>,
}

#[godot_api]
impl INode for GSSimPropFieldTicker {
    fn process(&mut self, delta: f64) {
        let Some((field, node)) = self.of.as_mut().filter(|(_, n)| n.is_instance_valid()) else {
            return;
        };
        let waiting = field.bind_mut().play(delta);
        if waiting > 0 {
            transport::tell(&mut node.clone().upcast::<Object>());
        }
    }
}
