//! `GSSimFlights`: Fatal Contact's rockets and grenades in flight (`fc_projectiles.gd`). It holds where each is, flies
//! the ones whose sweep meets nothing, and hands back only the ones the script must act on: a fuse or a life that ran
//! out, or a contact for one that goes off on it. With the combat manager told (`set_combat`) the sweeps against bodies, what
//! they leave out and a grenade's bounce or stop on anything (`set_touch`) are made here too; without it a body's bounds on
//! the line are handed back as `SWEEP`. Detonations stay with the script. A mine
//! (`mine_kind`) goes off when a player walks into its cone, and a locked launcher's missile (`seeker_kind`, `hold`) is
//! guided from the tick it is taken in (`add_spawn`).

use std::time::Instant;

use godot::classes::{
    PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, RigidBody3D, World3D,
};
use godot::prelude::*;
use gs_sim_weapon::bullet::{V3, WorldHit, WorldTrace};
use gs_sim_weapon::flights::{Bounce, Flight, Move};
use gs_sim_weapon::homing::{Homing, cone_pick, steer};

use crate::flat_trace::GSSimFlatBvh;
use crate::flight_sweep::{Contact, FlatWorld, Grace, Line, Passing, Sweeper};
use crate::gs_combat::resolve::struck;
use crate::player_state::GSSimPlayerState;
use crate::seeker::{Sensed, sensed};
use crate::shots::GSSimShots;
use crate::spawn_sight::Cell;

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
    /// What its sweeps leave out, with the combat manager told.
    passing: Passing,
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
    /// The map of a floor and boxes that stands for the space.
    flat: Option<FlatWorld>,
    /// The mask of `query` without the jail's glass, and the cell whose glass stops a shot from inside.
    mask: u32,
    cell: Option<Cell>,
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
                    [point, normal] => Met::At(*point, *normal),
                    _ => Met::Something,
                };
            }
            return if got.booleanize() {
                Met::Something
            } else {
                Met::Nothing
            };
        }
        if let Some(flat) = &self.flat {
            return match flat.ray(v3(from), v3(direction), distance) {
                Some(hit) => Met::At(vector(hit.point), vector(hit.normal)),
                None => Met::Nothing,
            };
        }
        let Some(space) = &mut self.space else {
            return Met::Nothing;
        };
        if let Some(cell) = &self.cell {
            self.query.set_collision_mask(cell.mask(from, self.mask));
        }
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

impl WorldTrace for World<'_> {
    fn ray(&mut self, from: V3, dir: V3, max: f64) -> Option<WorldHit> {
        let start = vector(from);
        match self.hit(start, vector(dir), max) {
            Met::Nothing => None,
            Met::Something => Some(struck(0.0, start, Vector3::ZERO)),
            Met::At(point, normal) => {
                Some(struck(f64::from(start.distance_to(point)), point, normal))
            }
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
    /// Told by `set_combat`: every sweep is made here, against its bodies when it is still there.
    combat: Option<Option<InstanceId>>,
    grace: Grace,
    cell: Option<Cell>,
    flat: Option<FlatWorld>,
    /// The game's trace kinds `fly` tells apart (`trace_kinds`), and whether it last told a flat world or a cell.
    kinds: Vec<InstanceId>,
    on_flat: bool,
    in_cell: bool,
}

impl GSSimFlights {
    /// Whether a trace of this `kind` flies over its physics space, its jail cell told.
    fn in_space(&mut self, trace: &Gd<Object>, kind: Option<InstanceId>) -> bool {
        let Some(kind) = kind else {
            return false;
        };
        let mut glass = None;
        if self.kinds.get(2) == Some(&kind) {
            glass = trace
                .get("glass")
                .try_to::<Option<Gd<Object>>>()
                .ok()
                .flatten();
        } else if self.kinds.get(1) != Some(&kind) {
            return false;
        }
        let pane_mask: u32 = glass
            .as_ref()
            .and_then(|g| g.get("glass_mask").try_to_relaxed().ok())
            .unwrap_or(0);
        let Some(glass) = glass.filter(|_| pane_mask != 0) else {
            if self.in_cell {
                self.in_cell = false;
                self.cell = None;
            }
            return true;
        };
        if glass.get_script().map(|s| s.instance_id()).as_ref() != self.kinds.get(3) {
            return false;
        }
        self.in_cell = true;
        self.cell = Some(Cell {
            glass_mask: pane_mask,
            world_mask: glass.get("world_mask").try_to_relaxed().unwrap_or(0),
            centre: glass.get("centre").try_to().unwrap_or_default(),
            radius: glass.get("radius").try_to_relaxed().unwrap_or(0.0),
            blocks: glass.get("block_shots").booleanize(),
        });
        true
    }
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
            passing: Passing::default(),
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
    pub(crate) fn add_spawn(
        &mut self,
        id: i64,
        position: Vector3,
        velocity: Vector3,
        times: PackedInt64Array,
        spawn: Gd<Object>,
        passes: bool,
    ) {
        crate::calls::hit("GSSimFlights.add_spawn");
        let gravity = spawn.get("gravity_scale").try_to_relaxed().unwrap_or(1.0);
        let owner: i64 = spawn.get("owner_entity").try_to_relaxed().unwrap_or(0);
        self.push(id, flight(position, velocity, &times, gravity), passes);
        if let Some(row) = self.rows.last_mut() {
            row.passing.owner = owner;
        }
        let Ok(kind) = spawn.get("id").try_to_relaxed::<StringName>() else {
            return;
        };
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
    pub(crate) fn set_trip_state(&mut self, players: Option<Gd<GSSimPlayerState>>) {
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
    pub(crate) fn hold(&mut self, owner: i64, mark: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimFlights.hold");
        self.locks.retain(|l| l.0 != owner);
        if let Some(mark) = mark {
            self.locks.push((owner, mark, Instant::now()));
        }
    }

    #[func]
    pub(crate) fn remove(&mut self, id: i64) {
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
    pub(crate) fn position_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.position_of");
        self.row(id)
            .map_or(Vector3::ZERO, |r| vector(r.flight.position))
    }

    #[func]
    pub(crate) fn velocity_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.velocity_of");
        self.row(id)
            .map_or(Vector3::ZERO, |r| vector(r.flight.velocity))
    }

    #[func]
    pub(crate) fn age_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimFlights.age_of");
        self.row(id).map_or(0, |r| r.flight.age)
    }

    #[func]
    pub(crate) fn set_position(&mut self, id: i64, position: Vector3) {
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
    pub(crate) fn set_touch(&mut self, id: i64, radius: f64, sticks: bool) {
        crate::calls::hit("GSSimFlights.set_touch");
        if let Some(r) = self.row_mut(id) {
            r.touch = Some((radius, sticks));
        }
    }

    /// How they bounce: speed kept into the surface and along it, the speed they stop below on a floor, and the bounces
    /// they stop after (0 for no limit).
    #[func]
    pub(crate) fn set_bounce(
        &mut self,
        bounce: f64,
        friction: f64,
        rest_speed: f64,
        max_bounces: i64,
    ) {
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
    pub(crate) fn bounces_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimFlights.bounces_of");
        self.row(id).map_or(0, |r| r.flight.bounces)
    }

    #[func]
    pub(crate) fn is_resting(&self, id: i64) -> bool {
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

    /// The body it is stuck to; null on the world, or once that body is gone.
    #[func]
    pub(crate) fn stuck_to(&self, id: i64) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimFlights.stuck_to");
        let (body, _) = self.row(id)?.on.as_ref()?;
        body.is_instance_valid().then(|| body.clone())
    }

    /// Where on [method stuck_to] it is, from that body's origin.
    #[func]
    pub(crate) fn stuck_offset(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.stuck_offset");
        self.row(id)
            .and_then(|r| r.on.as_ref())
            .map_or(Vector3::ZERO, |(_, offset)| *offset)
    }

    /// Every sweep from here on is made in [method tick], against the bodies of [param manager] (a `GSCombatManager`;
    /// null for none). The shooter's body is left out for [param thrown] seconds after a throw (one tick for a shot that
    /// goes off on contact) and for up to [param inside] seconds while the projectile is still in it. An impact goes off
    /// [param lift] metres off the surface.
    #[func]
    fn set_combat(&mut self, manager: Option<Gd<Object>>, thrown: f64, inside: f64, lift: f64) {
        crate::calls::hit("GSSimFlights.set_combat");
        self.combat = Some(manager.map(|m| m.instance_id()));
        self.grace = Grace {
            thrown,
            inside,
            lift,
        };
    }

    /// The hitbox sets this one was launched inside and passes through until it has left each; [param all] is for the
    /// whole flight.
    #[func]
    pub(crate) fn set_passing(&mut self, id: i64, sets: AnyArray, all: bool) {
        crate::calls::hit("GSSimFlights.set_passing");
        if let Some(r) = self.row_mut(id) {
            r.passing.sets = sets
                .iter_shared()
                .filter_map(|set| set.try_to::<Option<Gd<Node3D>>>().ok().flatten())
                .collect();
            r.passing.all = all;
        }
    }

    /// The jail cell of the next ticks, as [method GSSimSpawnSight.cell]; a [param glass_mask] of 0 is none.
    #[func]
    fn cell(
        &mut self,
        glass_mask: u32,
        world_mask: u32,
        centre: Vector3,
        radius: f64,
        blocks: bool,
    ) {
        crate::calls::hit("GSSimFlights.cell");
        self.cell = (glass_mask != 0).then_some(Cell {
            glass_mask,
            world_mask,
            centre,
            radius,
            blocks,
        });
    }

    /// The next ticks fly over a floor at [param floor_y] and the boxes of [param corners] walked by [param boxes], in
    /// place of a space; [param on] false goes back to the space.
    #[func]
    fn flat_world(
        &mut self,
        on: bool,
        boxes: Option<Gd<GSSimFlatBvh>>,
        corners: PackedVector3Array,
        floor_y: f64,
    ) {
        crate::calls::hit("GSSimFlights.flat_world");
        self.flat = on.then_some(FlatWorld {
            bvh: boxes,
            corners,
            floor_y,
        });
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

    /// The scripts [method fly] tells traces apart by: the flat one, the physics one, the glass one and the glass sight.
    #[func]
    fn trace_kinds(
        &mut self,
        flat: Gd<Object>,
        physics: Gd<Object>,
        glass: Gd<Object>,
        sight: Gd<Object>,
    ) {
        crate::calls::hit("GSSimFlights.trace_kinds");
        self.kinds = [flat, physics, glass, sight]
            .iter()
            .map(|script| script.instance_id())
            .collect();
    }

    /// [method tick] over the world [param trace] (a `GSTrace`, or null) sees: its flat map, its physics space, or else
    /// [param blocked].
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    pub(crate) fn fly(
        mut this: Gd<Self>,
        delta: f64,
        gravity: f64,
        damp: f64,
        shots: Option<Gd<GSSimShots>>,
        trace: Option<Gd<Object>>,
        blocked: Callable,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFlights.fly");
        let mut space = None;
        let mut mask = 0;
        let mut exclude = Array::<Rid>::new();
        let mut by_script = Callable::invalid();
        let mut observer = Callable::invalid();
        if let Some(mut trace) = trace {
            observer = trace
                .get("ray_observer")
                .try_to()
                .unwrap_or_else(|_| Callable::invalid());
            let kind = trace.get_script().map(|s| s.instance_id());
            let flat = this.bind().kinds.first().copied() == kind && kind.is_some();
            if flat && crate::flat_trace::prepare(&mut trace).is_some() {
                let boxes = trace
                    .get("_bvh")
                    .try_to::<Option<Gd<GSSimFlatBvh>>>()
                    .ok()
                    .flatten();
                let corners = trace.get("_corners").try_to().unwrap_or_default();
                let floor_y = trace.get("floor_y").try_to_relaxed().unwrap_or(0.0);
                let mut me = this.bind_mut();
                me.flat_world(true, boxes, corners, floor_y);
                me.on_flat = true;
            } else if this.bind_mut().in_space(&trace, kind) {
                if let Some(world) = trace
                    .get("_world")
                    .try_to::<Option<Gd<World3D>>>()
                    .ok()
                    .flatten()
                {
                    space = world.clone().get_direct_space_state();
                }
                mask = trace.get("collision_mask").try_to_relaxed().unwrap_or(0);
                for rid in trace
                    .get("exclude_rids")
                    .try_to::<VarArray>()
                    .unwrap_or_default()
                    .iter_shared()
                {
                    if let Ok(rid) = rid.try_to::<Rid>() {
                        exclude.push(rid);
                    }
                }
            } else {
                by_script = blocked;
            }
            let leaves = {
                let me = this.bind();
                me.on_flat && (by_script.is_valid() || !flat)
            };
            if leaves {
                let mut me = this.bind_mut();
                me.on_flat = false;
                me.flat_world(false, None, PackedVector3Array::new(), 0.0);
            }
        }
        Self::tick(
            this, delta, gravity, damp, shots, space, mask, exclude, by_script, observer,
        )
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
        let (mut rows, query, bounce, bodies_of, cell, flat, mut sweeper) = {
            let mut me = this.bind_mut();
            let query = me
                .query
                .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
                .clone();
            let sweeper = me.combat.map(|id| {
                let manager = id.and_then(|id| Gd::<Object>::try_from_instance_id(id).ok());
                Sweeper::new(manager, me.grace, delta)
            });
            let rows = std::mem::take(&mut me.rows);
            (
                rows,
                query,
                me.bounce,
                me.bodies,
                me.cell.clone(),
                me.flat.clone(),
                sweeper,
            )
        };
        let mut rigid = bodies_of
            .filter(|_| (blocked.is_valid() || flat.is_some()) && !rows.is_empty())
            .and_then(Bodies::of);
        let mut world = World {
            space,
            query,
            blocked: &blocked,
            flat,
            mask,
            cell,
        };
        world.query.set_collision_mask(mask);
        world.query.set_exclude(&exclude);
        world.query.set_collide_with_areas(false);
        world.query.set_collide_with_bodies(true);
        world.query.set_hit_from_inside(false);

        let lift = this.bind().grace.lift;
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
                    let passes = if sweeper.is_some() {
                        !row.passing.sets.is_empty()
                    } else {
                        row.passes
                    };
                    let bodies = passes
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
                    if let Some(sweeper) = &mut sweeper {
                        let contact = if bodies && sweeper.armed() {
                            let line = Line {
                                from,
                                direction,
                                distance,
                                age: row.flight.age,
                                fused: row.flight.fuse > 0,
                            };
                            sweeper.sweep(&mut world, &line, &mut row.passing)
                        } else {
                            match world.hit(at, along, distance) {
                                Met::Nothing => None,
                                Met::Something => Some(Contact {
                                    point: at,
                                    normal: Vector3::ZERO,
                                    body: None,
                                }),
                                Met::At(point, normal) => Some(Contact {
                                    point,
                                    normal,
                                    body: None,
                                }),
                            }
                        };
                        let swept = contact
                            .as_ref()
                            .map_or(distance, |c| f64::from(at.distance_to(c.point)));
                        if watched {
                            seen.push([at.to_variant(), along.to_variant(), swept.to_variant()]);
                        }
                        match (contact, row.touch) {
                            (None, _) => row.flight.advance(step),
                            (Some(c), Some((radius, sticks))) if row.flight.fuse > 0 => {
                                row.flight.touch(
                                    v3(c.point),
                                    v3(c.normal),
                                    radius,
                                    sticks,
                                    &bounce,
                                );
                                // A body that moves takes it with them.
                                row.on = c.body.filter(|_| sticks).map(|body| {
                                    let offset =
                                        vector(row.flight.position) - body.get_global_position();
                                    (body, offset)
                                });
                            }
                            (Some(c), _) => {
                                let off = c.normal.normalized_or_zero() * lift as f32;
                                row.flight.position = v3(c.point + off);
                                say(Self::DUE);
                                continue;
                            }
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
                        (Met::At(point, normal), Some((radius, sticks)))
                            if row.flight.fuse > 0 && normal != Vector3::ZERO =>
                        {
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
