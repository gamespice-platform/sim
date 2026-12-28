//! `GSSimFlights`: Fatal Contact's rockets and grenades in flight (`fc_projectiles.gd`). It holds where each is, flies
//! the ones whose sweep meets nothing, and hands back only the ones the script must act on: a fuse or a life that ran
//! out, a body's bounds on the line, a wall for one that goes off on contact. A grenade's bounce or stop on the world is
//! made here (`set_touch`); bounces off bodies, detonations and what a sweep leaves out stay with the script. A mine
//! (`mine_kind`) goes off when a player walks into its cone, and a locked launcher's missile (`seeker_kind`, `hold`) is
//! guided from the tick it is taken in (`add_spawn`).

use std::time::Instant;

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_weapon::bullet::V3;
use gs_sim_weapon::flights::{Bounce, Flight, Move};
use gs_sim_weapon::homing::{Homing, cone_pick, steer};

use crate::player_state::GSSimPlayerState;
use crate::seeker::{Sensed, sensed};
use crate::shots::GSSimShots;

/// Where a row is, for what draws it.
pub(crate) struct Seen {
    pub id: i64,
    pub position: Vector3,
    pub velocity: Vector3,
    /// It goes off on a fuse, not on contact.
    pub fused: bool,
    pub resting: bool,
}

struct Row {
    id: i64,
    flight: Flight,
    /// The body it is stuck to, and where on it.
    on: Option<(Gd<Node3D>, Vector3)>,
    /// It passes through bodies it was launched inside, a list the script prunes: the script sweeps it.
    passes: bool,
    /// Its radius and whether it sticks, for one that bounces or stops on the world here; `None` leaves that to the script.
    touch: Option<(f64, bool)>,
    /// The mark it is guided at, where on it, and how its seeker flies.
    homing: Option<(Gd<Node3D>, Vector3, Homing)>,
    mine: Option<Mine>,
}

/// What `mine_kind` says of a mine of that id.
#[derive(Clone, Copy)]
struct MineKind {
    arm_seconds: f64,
    cos_half: f64,
    range: f64,
    /// Feet to the middle of a body.
    lift: f64,
}

/// A mine that was laid: the way it faces, and whose it is.
#[derive(Clone, Copy)]
struct Mine {
    kind: MineKind,
    facing: V3,
    owner: i64,
}

/// What `seeker_kind` says of a guided launcher's missile.
#[derive(Clone, Copy)]
struct SeekerKind {
    homing: Homing,
    /// A lock is taken only for a shot fired this close to its mark, and this near it.
    cos_launch: f64,
    range: f64,
    /// Seconds a held lock lasts.
    hold_seconds: f64,
}

impl Mine {
    /// Whether an armed one has a living player of another side in its cone.
    fn tripped(&self, flight: &Flight, delta: f64, players: &[Sensed]) -> bool {
        let kind = self.kind;
        if flight.age as f64 * delta < kind.arm_seconds {
            return false;
        }
        let side = players
            .iter()
            .find(|p| p.id == self.owner)
            .map_or(0, |p| p.team);
        players.iter().any(|p| {
            if !p.alive || p.id == self.owner || (side > 0 && side == p.team) {
                return false;
            }
            let at = p.position;
            let point = [at[0] as f32, (at[1] + kind.lift) as f32, at[2] as f32];
            cone_pick(
                flight.position,
                self.facing,
                kind.cos_half,
                kind.range,
                &[point],
            )
            .is_some()
        })
    }
}

/// What a sweep met of the world.
enum Met {
    Nothing,
    /// Something a script ray named, or a hit without its place.
    Something,
    At(Vector3, Vector3),
}

/// What a sweep asks the world, for one tick.
struct World<'a> {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Gd<PhysicsRayQueryParameters3D>,
    blocked: &'a Callable,
}

impl World<'_> {
    /// What solid is on the line. A script world ray answers when there is one, else the space.
    fn hit(&mut self, from: Vector3, direction: Vector3, distance: f64) -> Met {
        if self.blocked.is_valid() {
            let args = [
                from.to_variant(),
                direction.to_variant(),
                distance.to_variant(),
            ];
            let got = self.blocked.call(&args);
            // `[point, normal]` of the contact, or a plain bool from a game that does not say where.
            if let Ok(contact) = got.try_to::<PackedVector3Array>() {
                return match contact.as_slice() {
                    [] => Met::Nothing,
                    [point, normal] if *normal != Vector3::ZERO => Met::At(*point, *normal),
                    _ => Met::Something,
                };
            }
            return if got.booleanize() {
                Met::Something
            } else {
                Met::Nothing
            };
        }
        let Some(space) = &mut self.space else {
            return Met::Nothing;
        };
        self.query.set_from(from);
        self.query.set_to(from + direction * distance as f32);
        let hit = space.intersect_ray(&self.query);
        if hit.is_empty() {
            return Met::Nothing;
        }
        let of = |key: &str| hit.get(key).and_then(|v| v.try_to::<Vector3>().ok());
        match (of("position"), of("normal")) {
            (Some(point), Some(normal)) => Met::At(point, normal),
            _ => Met::Something,
        }
    }
}

/// The moving bodies of a physics space (vehicles, props, wrecks): an analytic script world holds none of them.
struct Bodies {
    space: Gd<PhysicsDirectSpaceState3D>,
    query: Gd<PhysicsRayQueryParameters3D>,
}

impl Bodies {
    /// The space of [param node]'s world.
    fn of(node: InstanceId) -> Option<Self> {
        let node = Gd::<Node>::try_from_instance_id(node).ok()?;
        let space = node
            .get_viewport()?
            .find_world_3d()?
            .get_direct_space_state()?;
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_collision_mask(1);
        query.set_collide_with_areas(false);
        query.set_collide_with_bodies(true);
        query.set_hit_from_inside(false);
        Some(Self { space, query })
    }

    /// The first rigid body on the line, as contact and normal. Static colliders are the script world's to answer.
    fn hit(
        &mut self,
        from: Vector3,
        direction: Vector3,
        distance: f64,
    ) -> Option<(Vector3, Vector3)> {
        self.query.set_from(from);
        self.query.set_to(from + direction * distance as f32);
        let mut passed: Array<Rid> = Array::new();
        self.query.set_exclude(&passed);
        for _ in 0..8 {
            let hit = self.space.intersect_ray(&self.query);
            if hit.is_empty() {
                return None;
            }
            let rigid = hit
                .get("collider")
                .and_then(|v| v.try_to::<Gd<Object>>().ok())
                .is_some_and(|o| o.try_cast::<RigidBody3D>().is_ok());
            if rigid {
                let of = |key: &str| hit.get(key).and_then(|v| v.try_to::<Vector3>().ok());
                return of("position").zip(of("normal"));
            }
            passed.push(hit.get("rid")?.try_to::<Rid>().ok()?);
            self.query.set_exclude(&passed);
        }
        None
    }
}

fn v3(v: Vector3) -> V3 {
    [v.x, v.y, v.z]
}

fn vector(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

/// Every projectile in flight, in launch order.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlights {
    rows: Vec<Row>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
    bounce: Bounce,
    mines: Vec<(StringName, MineKind)>,
    seekers: Vec<(StringName, SeekerKind)>,
    /// The players mines are tripped by; `None` leaves them lying.
    players: Option<Gd<GSSimPlayerState>>,
    /// A node of the world whose moving bodies stop flights over a script world.
    bodies: Option<InstanceId>,
    /// `(owner, mark, since)`.
    locks: Vec<(i64, Gd<Node3D>, Instant)>,
}

impl GSSimFlights {
    /// Adds every row to `out`.
    pub(crate) fn seen(&self, out: &mut Vec<Seen>) {
        out.extend(self.rows.iter().map(|r| Seen {
            id: r.id,
            position: vector(r.flight.position),
            velocity: vector(r.flight.velocity),
            fused: r.flight.fuse > 0,
            resting: r.flight.resting,
        }));
    }

    fn row(&self, id: i64) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    fn row_mut(&mut self, id: i64) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.id == id)
    }

    fn push(&mut self, id: i64, flight: Flight, passes: bool) {
        self.rows.push(Row {
            id,
            flight,
            on: None,
            passes,
            touch: None,
            homing: None,
            mine: None,
        });
    }

    /// The mark for a shot of `owner`'s leaving `from` along `velocity`, using up the lock held.
    fn take_lock(
        &mut self,
        owner: i64,
        kind: SeekerKind,
        from: Vector3,
        velocity: Vector3,
    ) -> Option<Gd<Node3D>> {
        let i = self.locks.iter().position(|l| l.0 == owner)?;
        let (_, mark, since) = self.locks.swap_remove(i);
        let live = since.elapsed().as_secs_f64() <= kind.hold_seconds
            && mark.is_instance_valid()
            && mark.is_inside_tree();
        if !live {
            return None;
        }
        let to = mark.get_global_position() - from;
        let aimed = f64::from(to.length()) <= kind.range
            && f64::from(to.normalized_or_zero().dot(velocity.normalized_or_zero()))
                >= kind.cos_launch;
        aimed.then_some(mark)
    }
}

fn flight(position: Vector3, velocity: Vector3, times: &PackedInt64Array, gravity: f64) -> Flight {
    let t = |i: usize| times.get(i).unwrap_or(0);
    Flight {
        position: v3(position),
        velocity: v3(velocity),
        age: t(0),
        fuse: t(1),
        life: t(2),
        gravity_scale: gravity,
        resting: false,
        bounces: 0,
    }
}

/// Moves a resting projectile with the body it is stuck to; a body that is gone leaves it where it was.
fn follow(row: &mut Row) {
    let Some((body, offset)) = &row.on else {
        return;
    };
    if body.is_instance_valid() && body.is_inside_tree() {
        row.flight.position = v3(body.get_global_position() + *offset);
    } else {
        row.on = None;
    }
}

/// Turns a guided one toward its mark before it flies.
fn guide(row: &mut Row, delta: f64) {
    let Some((mark, offset, homing)) = &row.homing else {
        return;
    };
    if !row.flight.resting && mark.is_instance_valid() && mark.is_inside_tree() {
        let to = v3(mark.get_global_position() + *offset);
        row.flight.velocity = steer(row.flight.velocity, row.flight.position, to, homing, delta);
    }
}

#[godot_api]
impl GSSimFlights {
    /// Raised when a call here changes shape.
    #[constant]
    const API: i64 = 1;
    /// [method tick]: it goes off where it is, by its fuse.
    #[constant]
    const DUE: i64 = 1;
    /// [method tick]: aged and accelerated, but not moved: the script sweeps it.
    #[constant]
    const SWEEP: i64 = 2;
    /// [method tick]: moved, and its life is over.
    #[constant]
    const OVER: i64 = 3;

    /// Takes a projectile in, last in the order. [param times] is `[age, fuse, life]` in ticks.
    #[func]
    fn add(
        &mut self,
        id: i64,
        position: Vector3,
        velocity: Vector3,
        times: PackedInt64Array,
        gravity_scale: f64,
        passes: bool,
    ) {
        crate::calls::hit("GSSimFlights.add");
        self.push(
            id,
            flight(position, velocity, &times, gravity_scale),
            passes,
        );
    }

    /// [method add] for a projectile with its spawn: a mine is laid facing the way it was thrown, and a shooter's held
    /// lock guides it. Reads `id`, `owner_entity`, `gravity_scale`, `velocity` and `origin` of [param spawn].
    #[func]
    fn add_spawn(
        &mut self,
        id: i64,
        position: Vector3,
        velocity: Vector3,
        times: PackedInt64Array,
        spawn: Gd<Object>,
        passes: bool,
    ) {
        crate::calls::hit("GSSimFlights.add_spawn");
        let gravity = spawn.get("gravity_scale").try_to().unwrap_or(1.0);
        self.push(id, flight(position, velocity, &times, gravity), passes);
        let Ok(kind) = spawn.get("id").try_to::<StringName>() else {
            return;
        };
        let owner: i64 = spawn.get("owner_entity").try_to().unwrap_or(0);
        let thrown: Vector3 = spawn.get("velocity").try_to().unwrap_or(velocity);
        if let Some(&(_, mine)) = self.mines.iter().find(|m| m.0 == kind) {
            let facing = v3(Vector3::new(thrown.x, 0.0, thrown.z).normalized_or_zero());
            if let Some(row) = self.rows.last_mut() {
                row.mine = Some(Mine {
                    kind: mine,
                    facing,
                    owner,
                });
            }
        }
        if let Some(&(_, seeker)) = self.seekers.iter().find(|s| s.0 == kind) {
            let from: Vector3 = spawn.get("origin").try_to().unwrap_or(position);
            let mark = self.take_lock(owner, seeker, from, thrown);
            if let (Some(mark), Some(row)) = (mark, self.rows.last_mut()) {
                row.homing = Some((mark, Vector3::ZERO, seeker.homing));
            }
        }
    }

    /// Projectiles of [param kind] are mines: after [param arm_seconds], a living player of another side inside the
    /// cone ([param cos_half] of half its arc, [param range] long, met at [param lift] above the feet) sets one off.
    #[func]
    fn mine_kind(
        &mut self,
        kind: StringName,
        arm_seconds: f64,
        cos_half: f64,
        range: f64,
        lift: f64,
    ) {
        crate::calls::hit("GSSimFlights.mine_kind");
        self.mines.retain(|m| m.0 != kind);
        self.mines.push((
            kind,
            MineKind {
                arm_seconds,
                cos_half,
                range,
                lift,
            },
        ));
    }

    /// Projectiles of [param kind] home on their shooter's lock: [param turn] radians a second, a top attack
    /// [param loft] high (0 flies straight). The lock lasts [param hold_seconds] and is taken only for a shot within
    /// [param range] of its mark and [param cos_launch] of the line to it.
    #[func]
    fn seeker_kind(
        &mut self,
        kind: StringName,
        turn: f64,
        loft: f64,
        cos_launch: f64,
        range: f64,
        hold_seconds: f64,
    ) {
        crate::calls::hit("GSSimFlights.seeker_kind");
        self.seekers.retain(|s| s.0 != kind);
        self.seekers.push((
            kind,
            SeekerKind {
                homing: Homing { turn, loft },
                cos_launch,
                range,
                hold_seconds,
            },
        ));
    }

    /// The table of players that trip mines.
    #[func]
    fn set_trip_state(&mut self, players: Option<Gd<GSSimPlayerState>>) {
        crate::calls::hit("GSSimFlights.set_trip_state");
        self.players = players;
    }

    /// Makes the rigid bodies of [param node]'s physics world stop flights whose world is a script ray (an analytic
    /// map holds no vehicles). `null` turns it off.
    #[func]
    fn set_bodies(&mut self, node: Option<Gd<Node>>) {
        crate::calls::hit("GSSimFlights.set_bodies");
        self.bodies = node.map(|n| n.instance_id());
    }

    /// [param owner]'s launcher is locked on [param mark] from now; `null` lets it go.
    #[func]
    fn hold(&mut self, owner: i64, mark: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimFlights.hold");
        self.locks.retain(|l| l.0 != owner);
        if let Some(mark) = mark {
            self.locks.push((owner, mark, Instant::now()));
        }
    }

    #[func]
    fn remove(&mut self, id: i64) {
        crate::calls::hit("GSSimFlights.remove");
        self.rows.retain(|r| r.id != id);
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimFlights.clear");
        self.rows.clear();
        self.locks.clear();
    }

    #[func]
    fn position_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.position_of");
        self.row(id)
            .map_or(Vector3::ZERO, |r| vector(r.flight.position))
    }

    #[func]
    fn velocity_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.velocity_of");
        self.row(id)
            .map_or(Vector3::ZERO, |r| vector(r.flight.velocity))
    }

    #[func]
    fn age_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimFlights.age_of");
        self.row(id).map_or(0, |r| r.flight.age)
    }

    #[func]
    fn set_position(&mut self, id: i64, position: Vector3) {
        crate::calls::hit("GSSimFlights.set_position");
        if let Some(r) = self.row_mut(id) {
            r.flight.position = v3(position);
        }
    }

    #[func]
    fn set_velocity(&mut self, id: i64, velocity: Vector3) {
        crate::calls::hit("GSSimFlights.set_velocity");
        if let Some(r) = self.row_mut(id) {
            r.flight.velocity = v3(velocity);
        }
    }

    /// Age, fuse and life, in ticks.
    #[func]
    fn set_times(&mut self, id: i64, age: i64, fuse: i64, life: i64) {
        crate::calls::hit("GSSimFlights.set_times");
        if let Some(r) = self.row_mut(id) {
            r.flight.age = age;
            r.flight.fuse = fuse;
            r.flight.life = life;
        }
    }

    /// Whether the script still has bodies this one passes through.
    #[func]
    fn set_passes(&mut self, id: i64, passes: bool) {
        crate::calls::hit("GSSimFlights.set_passes");
        if let Some(r) = self.row_mut(id) {
            r.passes = passes;
        }
    }

    /// This one bounces off the world, or with [param sticks] stops on it, in [method tick] while it has a fuse.
    #[func]
    fn set_touch(&mut self, id: i64, radius: f64, sticks: bool) {
        crate::calls::hit("GSSimFlights.set_touch");
        if let Some(r) = self.row_mut(id) {
            r.touch = Some((radius, sticks));
        }
    }

    /// How they bounce: speed kept into the surface and along it, the speed they stop below on a floor, and the bounces
    /// they stop after (0 for no limit).
    #[func]
    fn set_bounce(&mut self, bounce: f64, friction: f64, rest_speed: f64, max_bounces: i64) {
        crate::calls::hit("GSSimFlights.set_bounce");
        self.bounce = Bounce {
            bounce,
            friction,
            rest_speed,
            max_bounces,
            ..self.bounce
        };
    }

    /// A floor met slower than `impact` metres a second into it is rolled along, keeping `keep` of its speed each
    /// contact, instead of bounced off; 0 for never.
    #[func]
    fn set_roll(&mut self, impact: f64, keep: f64) {
        crate::calls::hit("GSSimFlights.set_roll");
        self.bounce.roll_impact = impact;
        self.bounce.roll_keep = keep;
    }

    #[func]
    fn set_bounces(&mut self, id: i64, bounces: i64) {
        crate::calls::hit("GSSimFlights.set_bounces");
        if let Some(r) = self.row_mut(id) {
            r.flight.bounces = bounces;
        }
    }

    #[func]
    fn bounces_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimFlights.bounces_of");
        self.row(id).map_or(0, |r| r.flight.bounces)
    }

    #[func]
    fn is_resting(&self, id: i64) -> bool {
        crate::calls::hit("GSSimFlights.is_resting");
        self.row(id).is_some_and(|r| r.flight.resting)
    }

    /// It stopped: on the floor, or on [param body] at [param offset] from it.
    #[func]
    fn rest(&mut self, id: i64, body: Option<Gd<Node3D>>, offset: Vector3) {
        crate::calls::hit("GSSimFlights.rest");
        if let Some(r) = self.row_mut(id) {
            r.flight.resting = true;
            r.on = body.map(|b| (b, offset));
        }
    }

    /// Guides this one at [param mark] (at [param offset] from its origin), turning [param turn] radians a second;
    /// [param loft] above 0 is a top attack that high. A mark that is gone leaves it flying straight.
    #[func]
    fn set_homing(&mut self, id: i64, mark: Gd<Node3D>, offset: Vector3, turn: f64, loft: f64) {
        crate::calls::hit("GSSimFlights.set_homing");
        if let Some(r) = self.row_mut(id) {
            r.homing = Some((mark, offset, Homing { turn, loft }));
        }
    }

    /// Flies everything one tick. `[index, what]` pairs, last projectile first, for the ones the script must act on.
    ///
    /// [param damp] is what a fused one keeps of its speed. [param shots] has the hitbox sets posed for now; without it
    /// every sweep is the script's. The world is [param blocked] (`func(from, direction, distance)` returning the contact as `[point, normal]`, empty for none, or a bool) when valid,
    /// else [param space] by [param mask] and [param exclude], else empty. [param observer] is told every sweep made here.
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    fn tick(
        mut this: Gd<Self>,
        delta: f64,
        gravity: f64,
        damp: f64,
        shots: Option<Gd<GSSimShots>>,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: u32,
        exclude: Array<Rid>,
        blocked: Callable,
        observer: Callable,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFlights.tick");
        // The players are read only while a mine lies.
        let players = {
            let me = this.bind();
            match &me.players {
                Some(state) if me.rows.iter().any(|r| r.mine.is_some()) => sensed(state),
                _ => Vec::new(),
            }
        };
        // Taken out, so a script world ray that reads a projectile meets no live borrow.
        let (mut rows, query, bounce, bodies_of) = {
            let mut me = this.bind_mut();
            let query = me
                .query
                .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
                .clone();
            (std::mem::take(&mut me.rows), query, me.bounce, me.bodies)
        };
        let mut rigid = bodies_of
            .filter(|_| blocked.is_valid() && !rows.is_empty())
            .and_then(Bodies::of);
        let mut world = World {
            space,
            query,
            blocked: &blocked,
        };
        world.query.set_collision_mask(mask);
        world.query.set_exclude(&exclude);
        world.query.set_collide_with_areas(false);
        world.query.set_collide_with_bodies(true);
        world.query.set_hit_from_inside(false);

        let watched = observer.is_valid();
        let mut seen: Vec<[Variant; 3]> = Vec::new();
        let mut out: Vec<i32> = Vec::new();
        for (i, row) in rows.iter_mut().enumerate().rev() {
            let mut say = |what: i64| out.extend([i as i32, what as i32]);
            guide(row, delta);
            if row
                .mine
                .is_some_and(|m| m.tripped(&row.flight, delta, &players))
            {
                say(Self::DUE);
                continue;
            }
            match row.flight.begin(delta, gravity, damp) {
                Move::Due => {
                    say(Self::DUE);
                    continue;
                }
                Move::Rest => follow(row),
                Move::Still => {}
                Move::Fly {
                    step,
                    direction,
                    distance,
                } => {
                    let from = row.flight.position;
                    let bodies = row.passes
                        || shots
                            .as_ref()
                            .is_none_or(|s| s.bind().meets(from, direction, distance));
                    let (at, along) = (vector(from), vector(direction));
                    // A hull the script world knows nothing of, with nothing nearer on the line.
                    let hull = rigid
                        .as_mut()
                        .and_then(|r| r.hit(at, along, distance))
                        .filter(|&(point, _)| {
                            let near = f64::from(at.distance_to(point));
                            shots
                                .as_ref()
                                .is_some_and(|s| !s.bind().meets(from, direction, near))
                                && matches!(world.hit(at, along, near), Met::Nothing)
                        });
                    if let Some((point, normal)) = hull {
                        match row.touch {
                            Some((radius, sticks)) if row.flight.fuse > 0 => {
                                row.flight
                                    .touch(v3(point), v3(normal), radius, sticks, &bounce);
                            }
                            _ => {
                                row.flight.position = v3(point + normal * 0.05);
                                say(Self::DUE);
                                continue;
                            }
                        }
                        if watched {
                            let swept = f64::from(at.distance_to(point));
                            seen.push([at.to_variant(), along.to_variant(), swept.to_variant()]);
                        }
                        if row.flight.life_over() {
                            say(Self::OVER);
                        }
                        continue;
                    }
                    let met = if bodies {
                        Met::Something
                    } else {
                        world.hit(at, along, distance)
                    };
                    let swept = match (met, row.touch) {
                        (Met::Nothing, _) => {
                            row.flight.advance(step);
                            distance
                        }
                        (Met::At(point, normal), Some((radius, sticks))) if row.flight.fuse > 0 => {
                            row.flight
                                .touch(v3(point), v3(normal), radius, sticks, &bounce);
                            f64::from(at.distance_to(point))
                        }
                        _ => {
                            say(Self::SWEEP);
                            continue;
                        }
                    };
                    if watched {
                        seen.push([at.to_variant(), along.to_variant(), swept.to_variant()]);
                    }
                }
            }
            if row.flight.life_over() {
                say(Self::OVER);
            }
        }
        this.bind_mut().rows = rows;
        for sweep in &seen {
            observer.call(sweep);
        }
        PackedInt32Array::from(out.as_slice())
    }
}
