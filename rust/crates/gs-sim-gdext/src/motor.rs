//! `GSSimFpsBody`: gs-player-controller's `GSFpsPhysicsBody` queries (sweep, rest contact,
//! overlap) run natively over the same physics space, to the bit (see `gs-sim-motor`).
//!
//! A hit comes back as a `PackedFloat64Array`, empty for a miss, else
//! `[fraction, nx, ny, nz, px, py, pz, depth, id_lo, id_hi]`: the collider id in two 32-bit
//! halves, since an object id need not fit a double.

use crate::hulls::GSSimHullWorld;
use crate::motor_places::Ask;
use crate::trace_mirror::GSSimTraceMirror;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{
    CapsuleShape3D, Os, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    PhysicsShapeQueryParameters3D,
};
use godot::prelude::*;
use gs_sim_motor::audit::Audit;
use gs_sim_motor::flat::{FlatWorld, Plane as FlatPlane};
use gs_sim_motor::full::{self, FullIn, FullTun, MoveCounters, Moves};
use gs_sim_motor::glide::{self, GlideTun};
use gs_sim_motor::ladder::{self, LadderTun};
use gs_sim_motor::memo::MemoSpace;
use gs_sim_motor::mirror_world::MirrorWorld;
use gs_sim_motor::places::{Places, Visit, Visited};
use gs_sim_motor::slide::{Aabb as SlideBox, Mover, Tun};
use gs_sim_motor::swim::{self, SwimTun};
use gs_sim_motor::tick::{self, Post, State, TickCounters, TickTun};
use gs_sim_motor::trace::SharedWorld;
use gs_sim_motor::{Body, Contact, Hit, Masks, Space, Vec3 as V3, site};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// Whether the engine queries and the whole tick are timed (`GSSimFpsBody.set_profile`): off,
/// nothing but one relaxed load per query.
static PROFILE: AtomicBool = AtomicBool::new(false);
/// Per slot a count then nanoseconds: cast, rest, overlap, ray, then the `motor_tick` calls.
static PROF: [AtomicU64; 2 * PROF_SLOTS] = [const { AtomicU64::new(0) }; 2 * PROF_SLOTS];
const PROF_SLOTS: usize = 5;
const PROF_TICK: usize = 4;

#[inline]
fn prof_start() -> Option<Instant> {
    PROFILE.load(Ordering::Relaxed).then(Instant::now)
}

const N_STAGES: usize = site::STAGES.len();
const N_STEPS: usize = site::STEPS.len();
/// The four queries again, split by where the motor asked them ([`site::current`]): per
/// (stage, step, query) a count then nanoseconds.
static SITES: [AtomicU64; 2 * N_STAGES * N_STEPS * 4] =
    [const { AtomicU64::new(0) }; 2 * N_STAGES * N_STEPS * 4];
const QUERY_NAMES: [&str; 4] = ["cast", "rest", "overlap", "ray"];

#[inline]
fn prof_end(slot: usize, at: Option<Instant>) {
    if let Some(t) = at {
        let ns = t.elapsed().as_nanos() as u64;
        PROF[2 * slot].fetch_add(1, Ordering::Relaxed);
        PROF[2 * slot + 1].fetch_add(ns, Ordering::Relaxed);
        if slot < 4 {
            let (stage, step) = site::current();
            let i = ((stage as usize).min(N_STAGES - 1) * N_STEPS
                + (step as usize).min(N_STEPS - 1))
                * 4
                + slot;
            SITES[2 * i].fetch_add(1, Ordering::Relaxed);
            SITES[2 * i + 1].fetch_add(ns, Ordering::Relaxed);
        }
    }
}

/// The per-site table as one line: `stage/step/query count us`, busiest first.
fn sites_line() -> String {
    let mut rows: Vec<(u64, u64, usize)> = (0..SITES.len() / 2)
        .map(|i| {
            (
                SITES[2 * i + 1].load(Ordering::Relaxed),
                SITES[2 * i].load(Ordering::Relaxed),
                i,
            )
        })
        .filter(|r| r.1 > 0)
        .collect();
    rows.sort_unstable_by_key(|r| std::cmp::Reverse(r.0));
    let ticks = PROF[2 * PROF_TICK].load(Ordering::Relaxed);
    let mut out = format!("GS_SIM_SITES ticks={ticks}");
    for (ns, n, i) in rows {
        let q = i % 4;
        let step = (i / 4) % N_STEPS;
        let stage = i / 4 / N_STEPS;
        out.push_str(&format!(
            " | {}/{}/{} {} {}us",
            site::STAGES[stage],
            site::STEPS[step],
            QUERY_NAMES[q],
            n,
            ns / 1000
        ));
    }
    out
}

/// The engine side of [`Space`]: one capsule and one set of query parameters, written only when a
/// value changes (a property write on an engine object is a call).
struct GdSpace {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    shape: Gd<CapsuleShape3D>,
    params: Gd<PhysicsShapeQueryParameters3D>,
    ray: Gd<PhysicsRayQueryParameters3D>,
    ray_mask: i64,
    at: Option<V3>,
    /// The motion last written to `params` (zero for rests and overlaps).
    motion: V3,
    /// The ray's ends last written to `ray`.
    ray_ends: Option<(V3, V3)>,
    /// The result keys, built once: a `&str` key is a new string and Variant on every lookup.
    keys: Keys,
    /// A collision mirror asked every query beside the space, for a parity audit
    /// (`set_trace_audit`); the space still answers.
    audit: Option<Box<Audit>>,
}

struct Keys {
    normal: Variant,
    point: Variant,
    position: Variant,
    collider_id: Variant,
}

#[inline]
fn gv(v: V3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

const ZERO3: V3 = V3::new(0.0, 0.0, 0.0);

#[inline]
fn same_bits(a: V3, b: V3) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.z.to_bits() == b.z.to_bits()
}

impl GSSimFpsBody {
    /// [`GSSimFpsBody::overlaps`] for a caller in this crate (the batch's crouch).
    pub(crate) fn crouch_overlaps(
        &mut self,
        at: V3,
        height: f64,
        radius: f64,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> bool {
        let m = Masks {
            collision: collision_mask,
            pass_out: pass_out_mask,
        };
        self.body.overlaps(&mut self.space, at, height, radius, m)
    }

    /// The trace provider every query of this body is answered from in place of the physics
    /// space; `None` goes back to the space. A collision-model mirror of the map plugs in here.
    pub(crate) fn set_trace_world(&mut self, world: Option<SharedWorld>) {
        self.body.set_world(world);
    }
}

pub(crate) fn mv(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}

/// A missing key reads as nil, which converts to neither type: the same zero a missing key gave.
fn contact(
    d: &VarDictionary,
    normal_key: &Variant,
    point_key: &Variant,
    id_key: &Variant,
) -> Option<Contact> {
    if d.is_empty() {
        return None;
    }
    let normal = d
        .get_or_nil(normal_key)
        .try_to::<Vector3>()
        .unwrap_or(Vector3::ZERO);
    let point = d
        .get_or_nil(point_key)
        .try_to::<Vector3>()
        .unwrap_or(Vector3::ZERO);
    let collider_id = d.get_or_nil(id_key).try_to::<i64>().unwrap_or(0);
    Some(Contact {
        normal: mv(normal),
        point: mv(point),
        collider_id,
    })
}

impl GdSpace {
    fn new() -> Self {
        let shape = CapsuleShape3D::new_gd();
        let mut params = PhysicsShapeQueryParameters3D::new_gd();
        params.set_shape(&shape);
        params.set_collide_with_bodies(true);
        params.set_collide_with_areas(false);
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collide_with_areas(false);
        Self {
            space: None,
            shape,
            params,
            ray,
            ray_mask: -1,
            at: None,
            motion: ZERO3,
            ray_ends: None,
            keys: Keys {
                normal: "normal".to_variant(),
                point: "point".to_variant(),
                position: "position".to_variant(),
                collider_id: "collider_id".to_variant(),
            },
            audit: None,
        }
    }

    fn place(&mut self, at: V3, motion: Option<V3>) {
        if self.at != Some(at) {
            self.params
                .set_transform(Transform3D::new(Basis::IDENTITY, gv(at)));
            self.at = Some(at);
        }
        let m = motion.unwrap_or(ZERO3);
        // Bitwise, so a -0.0 or a NaN is written as given, as every cast wrote it before.
        if !same_bits(m, self.motion) {
            self.params.set_motion(gv(m));
            self.motion = m;
        }
    }
}

impl Space for GdSpace {
    fn set_radius(&mut self, radius: f32) {
        self.shape.set_radius(radius);
        if let Some(a) = &mut self.audit {
            a.set_radius(radius);
        }
    }

    fn set_height(&mut self, height: f32) {
        self.shape.set_height(height);
        if let Some(a) = &mut self.audit {
            a.set_height(height);
        }
    }

    fn set_mask(&mut self, mask: i64) {
        self.params.set_collision_mask(mask as u32);
        if let Some(a) = &mut self.audit {
            a.set_mask(mask);
        }
    }

    fn cast(&mut self, from: V3, motion: V3) -> Option<(f32, f32)> {
        self.place(from, Some(motion));
        let space = self.space.as_mut()?;
        let at = prof_start();
        let r = space.cast_motion(&self.params);
        prof_end(0, at);
        let s = r.as_slice();
        let r = (s.len() >= 2).then(|| (s[0], s[1]));
        if let Some(a) = &mut self.audit {
            a.cast(from, motion, r);
        }
        r
    }

    fn rest(&mut self, at: V3) -> Option<Contact> {
        self.place(at, None);
        let space = self.space.as_ref()?;
        let t = prof_start();
        let k = &self.keys;
        let r = contact(
            &space.get_rest_info(&self.params),
            &k.normal,
            &k.point,
            &k.collider_id,
        );
        prof_end(1, t);
        if let Some(a) = &mut self.audit {
            a.rest(at, r);
        }
        r
    }

    fn overlap(&mut self, at: V3) -> bool {
        self.place(at, None);
        let Some(space) = self.space.as_mut() else {
            return false;
        };
        let t = prof_start();
        let r = !space
            .intersect_shape_ex(&self.params)
            .max_results(1)
            .done()
            .is_empty();
        prof_end(2, t);
        if let Some(a) = &mut self.audit {
            a.overlap(at, r);
        }
        r
    }

    fn ray(&mut self, from: V3, to: V3, mask: i64) -> Option<Contact> {
        if !matches!(self.ray_ends, Some((f, t)) if same_bits(f, from) && same_bits(t, to)) {
            self.ray.set_from(gv(from));
            self.ray.set_to(gv(to));
            self.ray_ends = Some((from, to));
        }
        if mask != self.ray_mask {
            self.ray.set_collision_mask(mask as u32);
            self.ray_mask = mask;
        }
        let space = self.space.as_mut()?;
        let at = prof_start();
        let k = &self.keys;
        let r = contact(
            &space.intersect_ray(&self.ray),
            &k.normal,
            &k.position,
            &k.collider_id,
        );
        prof_end(3, at);
        r
    }
}

/// A collision body for one player's motor, over a physics space the script hands it.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimFpsBody {
    pub(crate) body: Body,
    /// The engine queries; a whole native tick ([`GSSimFpsBody::tick_into`]) repeats none.
    space: MemoSpace<GdSpace>,
    boxes: Vec<SlideBox>,
    /// The players' world hulls mode 3 gathers from, and this body's slot in it.
    world: Option<(Gd<GSSimHullWorld>, i64)>,
    /// The engine checks a slide normal only in debug builds; the script's answer follows that.
    math_checks: bool,
}

#[godot_api]
impl IRefCounted for GSSimFpsBody {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            body: Body::default(),
            space: MemoSpace::new(GdSpace::new()),
            boxes: Vec::new(),
            world: None,
            math_checks: Os::singleton().is_debug_build(),
        }
    }
}

pub(crate) fn packed(h: &Hit) -> PackedFloat64Array {
    if !h.hit {
        return PackedFloat64Array::new();
    }
    let id = h.collider_id as u64;
    PackedFloat64Array::from(
        &[
            h.fraction,
            h.normal.x as f64,
            h.normal.y as f64,
            h.normal.z as f64,
            h.point.x as f64,
            h.point.y as f64,
            h.point.z as f64,
            h.depth,
            (id & 0xffff_ffff) as f64,
            (id >> 32) as f64,
        ][..],
    )
}

/// Tick tunables: the slide's seven (see `move_slide`), then `jump_velocity, ground_snap,
/// ground_snap_distance, crest_launch_speed_scale, max_speed, stop_speed, air_friction,
/// max_velocity, backward_speed_scale, max_air_wish_speed, wall_slide_speed,
/// wall_run_vertical_damping`.
pub(crate) const TICK_TUN_LEN: usize = 19;

fn slide_tun(p: &[f64], math_checks: bool) -> Tun {
    Tun {
        max_slide_iterations: p[0] as i64,
        crease_slide: p[1] != 0.0,
        skin_width: p[2],
        max_slide_planes: p[3] as i64,
        step_height: p[4],
        radius: p[5],
        max_slope: p[6],
        math_checks,
    }
}

fn tick_tun(p: &[f64]) -> TickTun {
    TickTun {
        jump_velocity: p[7],
        ground_snap: p[8] != 0.0,
        ground_snap_distance: p[9],
        crest_launch_speed_scale: p[10],
        max_speed: p[11],
        stop_speed: p[12],
        air_friction: p[13],
        max_velocity: p[14],
        backward_speed_scale: p[15],
        max_air_wish_speed: p[16],
        wall_slide_speed: p[17],
        wall_run_vertical_damping: p[18],
        edge_friction: p.get(EDGE_TUN_AT).copied().unwrap_or(1.0),
        edge_friction_reach: p.get(EDGE_TUN_AT + 1).copied().unwrap_or(0.0),
        edge_friction_drop: p.get(EDGE_TUN_AT + 2).copied().unwrap_or(0.0),
    }
}

/// Where the whole tick's tun carries the edge friction (gs-player-controller's `edge_friction`,
/// `edge_friction_reach`, `edge_friction_drop`), after the crouch's six values. A shorter tun (the
/// tick halves', an older script's) has edge friction off.
pub const EDGE_TUN_AT: usize = gs_sim_motor::crouch::TUN_AT + gs_sim_motor::crouch::TUN_LEN;

/// The whole tick's 16 clock values after `tick_vals`: the 13 timers then the wall normal.
fn push_clocks(o: &mut Vec<f64>, mv: &Moves) {
    o.extend_from_slice(&[
        mv.time_since_jump,
        mv.time_since_grounded,
        mv.time_since_jump_pressed,
        mv.slide_time,
        mv.slide_cooldown_left,
        mv.launch_cooldown_left,
        mv.dash_cooldown_left,
        mv.wall_run_cooldown_left,
        mv.wall_run_time,
        mv.wall_run_spent as i64 as f64,
        mv.wall_jump_count as f64,
        mv.wall_jumps_in_air as f64,
        mv.wall_jump_heading as f64,
        mv.wall_normal.x as f64,
        mv.wall_normal.y as f64,
        mv.wall_normal.z as f64,
    ]);
}

/// Where the whole tick's tun may carry a custom mode's tail ([`swim::SwimTun`]), after the edge
/// friction's three values; the tick runs that mode where the state's mode is the tail's.
pub const SWIM_TUN_AT: usize = EDGE_TUN_AT + 3;

#[inline]
fn v3(p: &[f64], i: usize) -> V3 {
    V3::new(p[i] as f32, p[i + 1] as f32, p[i + 2] as f32)
}

/// The state block both tick halves take: `[px, py, pz, vx, vy, vz, nx, ny, nz, mode, id_lo,
/// id_hi, height]`.
const STATE_LEN: usize = 13;

fn read_state(p: &[f64]) -> State {
    State {
        position: v3(p, 0),
        velocity: v3(p, 3),
        ground_normal: v3(p, 6),
        mode: p[9] as i64,
        ground_id: ((p[10] as u64) | ((p[11] as u64) << 32)) as i64,
        height: p[12],
        surface_cleared: false,
    }
}

/// `[px, py, pz, vx, vy, vz, nx, ny, nz, mode, id_lo, id_hi, flags, depenetrated, embedded,
/// lifted, stuck, duplicate_plane, crease_legs, split_legs, world_touches, hull_blocks,
/// hull_stops]`.
fn tick_vals(
    s: &State,
    flags: i64,
    c: &TickCounters,
    m: &gs_sim_motor::slide::Counters,
) -> [f64; 23] {
    let id = s.ground_id as u64;
    [
        s.position.x as f64,
        s.position.y as f64,
        s.position.z as f64,
        s.velocity.x as f64,
        s.velocity.y as f64,
        s.velocity.z as f64,
        s.ground_normal.x as f64,
        s.ground_normal.y as f64,
        s.ground_normal.z as f64,
        s.mode as f64,
        (id & 0xffff_ffff) as f64,
        (id >> 32) as f64,
        flags as f64,
        c.depenetrated as f64,
        c.embedded as f64,
        c.lifted as f64,
        c.stuck as f64,
        c.duplicate_plane as f64,
        m.crease_leg_ticks as f64,
        m.split_leg_ticks as f64,
        m.world_touches as f64,
        m.hull_blocks as f64,
        m.hull_stops as f64,
    ]
}

fn tick_out(
    s: &State,
    flags: i64,
    c: &TickCounters,
    m: &gs_sim_motor::slide::Counters,
) -> PackedFloat64Array {
    PackedFloat64Array::from(&tick_vals(s, flags, c, m)[..])
}

/// Reads a packed array front to back.
struct Rd<'a> {
    p: &'a [f64],
    i: usize,
}

impl Rd<'_> {
    fn f(&mut self) -> f64 {
        self.i += 1;
        self.p[self.i - 1]
    }

    fn b(&mut self) -> bool {
        self.f() != 0.0
    }

    fn n(&mut self) -> i64 {
        self.f() as i64
    }

    fn v(&mut self) -> V3 {
        V3::new(self.f() as f32, self.f() as f32, self.f() as f32)
    }
}

/// The move tunables after the tick ones, in [`FullTun`]'s field order.
pub(crate) const FULL_TUN_LEN: usize = 56;

fn full_tun(p: &[f64]) -> FullTun {
    let mut r = Rd { p, i: TICK_TUN_LEN };
    // Set by `wall_run_requires_forward`'s value, which carries both entry rules: bit 0 forward, bit 1 sprint. No
    // column was added, so an addon and natives of different ages still agree on the layout.
    let wall_run_sprint;
    FullTun {
        can_jump: r.b(),
        auto_hop: r.b(),
        jump_buffer_time: r.f(),
        jump_cooldown: r.f(),
        coyote_time: r.f(),
        bhop_speed_cap_scale: r.f(),
        jump_adds_to_velocity: r.b(),
        launch_enabled: r.b(),
        launch_button: r.n(),
        launch_from_air: r.b(),
        launch_velocity: r.f(),
        launch_forward: r.f(),
        launch_cooldown: r.f(),
        dash_enabled: r.b(),
        dash_button: r.n(),
        dash_from_air: r.b(),
        dash_speed: r.f(),
        dash_cooldown: r.f(),
        dash_lift: r.f(),
        slide_enabled: r.b(),
        slide_duration: r.f(),
        slide_end_speed: r.f(),
        can_crouch: r.b(),
        slide_requires_sprint: r.b(),
        slide_min_speed: r.f(),
        slide_boost: r.f(),
        slide_max_speed: r.f(),
        slide_cooldown: r.f(),
        friction: r.f(),
        slide_friction: r.f(),
        accelerate: r.f(),
        slide_accelerate: r.f(),
        wall_run_enabled: r.b(),
        wall_jump_enabled: r.b(),
        wall_run_auto: r.b(),
        wall_run_on_jump: r.b(),
        wall_run_jump_min_speed: r.f(),
        wall_run_min_speed: r.f(),
        wall_max_angle_from_vertical: r.f(),
        wall_reach: r.f(),
        wall_run_max_time: r.f(),
        wall_run_end_speed: r.f(),
        wall_run_requires_forward: {
            let rules = r.n();
            wall_run_sprint = rules & 2 != 0;
            rules & 1 != 0
        },
        wall_run_requires_sprint: wall_run_sprint,
        wall_run_max_fall_speed: r.f(),
        wall_run_max_approach_angle: r.f(),
        wall_run_min_height: r.f(),
        wall_run_min_length: r.f(),
        wall_run_cooldown: r.f(),
        wall_run_jump_max_angle: r.f(),
        wall_run_turn_view: r.b(),
        wall_run_turn_view_max_angle: r.f(),
        wall_jump_max_per_wall: r.n(),
        wall_jump_max_per_air: r.n(),
        wall_jump_look_blend: r.f(),
        wall_jump_push_speed: r.f(),
        wall_jump_up_speed: r.f(),
    }
}

/// The inputs after the state block in `motor_tick`.
const FULL_IN_LEN: usize = 42;

/// The surface speed scale at `at`: a puddle in the open slows a runner on the ground.
fn wet_scale(space: &mut impl Space, at: V3, mask: i64) -> f64 {
    if !crate::puddle::over(at.x, at.z) {
        return 1.0;
    }
    let up = |d: f32| V3::new(at.x, at.y + d, at.z);
    match space.ray(up(1.9), up(9.0), mask) {
        Some(_) => 1.0,
        None => 0.9,
    }
}

fn full_in(p: &[f64]) -> (FullIn, Moves) {
    let mut r = Rd { p, i: STATE_LEN };
    let mut inp = FullIn {
        rest_ok: r.b(),
        rest_position: r.v(),
        delta: r.f(),
        buttons: r.n(),
        previous_buttons: r.n(),
        move_x: r.f(),
        move_y: r.f(),
        yaw: r.f(),
        ..FullIn::default()
    };
    let effects = r.n();
    inp.deny_move = effects & 1 != 0;
    inp.deny_jump = effects & 2 != 0;
    inp.deny_crouch = effects & 4 != 0;
    inp.effect_jump = r.f();
    inp.launch = r.f();
    inp.speed_base = r.f();
    inp.effect_max_speed = r.f();
    inp.surface_max_speed_scale = r.f();
    inp.surface_friction = r.f();
    inp.effect_friction = r.f();
    inp.surface_accelerate = r.f();
    inp.effect_accelerate = r.f();
    inp.air_accel = r.f();
    inp.push = r.v();
    inp.gravity = r.f();
    inp.wall_run_gravity = r.f();
    let mv = Moves {
        time_since_jump: r.f(),
        time_since_grounded: r.f(),
        time_since_jump_pressed: r.f(),
        slide_time: r.f(),
        slide_cooldown_left: r.f(),
        launch_cooldown_left: r.f(),
        dash_cooldown_left: r.f(),
        wall_run_cooldown_left: r.f(),
        wall_run_time: r.f(),
        wall_run_spent: r.b(),
        wall_jump_count: r.n(),
        wall_jumps_in_air: r.n(),
        wall_jump_heading: r.n(),
        wall_normal: r.v(),
    };
    (inp, mv)
}

impl GSSimFpsBody {
    /// The slide of `move_slide` against the map and, when `has_hulls`, `self.boxes`; `tun` has its 7 values.
    #[allow(clippy::too_many_arguments)]
    fn slide(
        &mut self,
        from: Vector3,
        velocity: Vector3,
        motion: Vector3,
        height: f64,
        mode: i64,
        flag: bool,
        tun: &PackedFloat64Array,
        has_hulls: bool,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        let p = tun.as_slice();
        let t = Tun {
            max_slide_iterations: p[0] as i64,
            crease_slide: p[1] != 0.0,
            skin_width: p[2],
            max_slide_planes: p[3] as i64,
            step_height: p[4],
            radius: p[5],
            max_slope: p[6],
            math_checks: self.math_checks,
        };
        let m = Masks {
            collision: collision_mask,
            pass_out: pass_out_mask,
        };
        let boxes = if has_hulls {
            Some(&self.boxes[..])
        } else {
            None
        };
        let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
        let (from, velocity, motion) = (mv(from), mv(velocity), mv(motion));
        let r = if mode == 0 {
            mover.move_walking(from, velocity, motion, height, flag)
        } else {
            mover.move_and_slide(from, velocity, motion, height, flag)
        };
        let c = mover.counters;
        let flags = r.blocked as i64
            | (r.ran_out as i64) << 1
            | (r.stopped_on_duplicate as i64) << 2
            | (r.met_steep_face as i64) << 3;
        PackedFloat64Array::from(
            &[
                r.position.x as f64,
                r.position.y as f64,
                r.position.z as f64,
                r.velocity.x as f64,
                r.velocity.y as f64,
                r.velocity.z as f64,
                r.travelled,
                flags as f64,
                c.crease_leg_ticks as f64,
                c.split_leg_ticks as f64,
                c.world_touches as f64,
                c.hull_blocks as f64,
                c.hull_stops as f64,
            ][..],
        )
    }
}

#[godot_api]
impl GSSimFpsBody {
    /// The physics space queried; a new one forgets the rest memo.
    #[func]
    pub(crate) fn set_space(&mut self, space: Option<Gd<PhysicsDirectSpaceState3D>>) {
        crate::calls::hit("GSSimFpsBody.set_space");
        self.space.inner.space = space;
        self.space.forget();
        self.body.invalidate();
    }

    /// Bodies left out of every query (the player's own collider); forgets the rest memo.
    #[func]
    pub(crate) fn set_exclude(&mut self, exclude: Array<Rid>) {
        crate::calls::hit("GSSimFpsBody.set_exclude");
        self.space.inner.params.set_exclude(&exclude);
        self.space.inner.ray.set_exclude(&exclude);
        self.space.forget();
        self.body.invalidate();
    }

    /// The world of a `GSFpsFlatBody` in place of a physics space: `boxes` is 6 floats a box
    /// (position, size), `planes` 4 a plane (normal, d), `floor_y` negative infinity for none.
    /// Every sweep, rest query and overlap is then answered from it ([`gs_sim_motor::flat`]) and
    /// `set_space` is not needed. An empty `boxes` and `planes` with `floor_y` set is a flat
    /// floor; `clear_flat_world` goes back to the physics space.
    #[func]
    fn set_flat_world(
        &mut self,
        floor_y: f64,
        boxes: PackedFloat32Array,
        planes: PackedFloat32Array,
    ) {
        crate::calls::hit("GSSimFpsBody.set_flat_world");
        let b = boxes.as_slice();
        let p = planes.as_slice();
        let world = FlatWorld {
            floor_y,
            boxes: b
                .as_chunks::<6>()
                .0
                .iter()
                .map(|c| SlideBox {
                    pos: V3::new(c[0], c[1], c[2]),
                    size: V3::new(c[3], c[4], c[5]),
                })
                .collect(),
            planes: p
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| FlatPlane {
                    normal: V3::new(c[0], c[1], c[2]),
                    d: c[3],
                })
                .collect(),
        };
        self.set_trace_world(Some(Arc::new(world)));
    }

    /// [`GSSimFpsBody::set_flat_world`] from the script body's own `boxes` (`AABB`) and `planes`
    /// (`Plane`).
    #[func]
    pub(crate) fn send_flat_boxes(&mut self, floor_y: f64, boxes: AnyArray, planes: AnyArray) {
        crate::calls::hit("GSSimFpsBody.send_flat_boxes");
        let mut packed_boxes = Vec::with_capacity(boxes.len() * 6);
        for b in crate::any_dict::array(boxes).iter_shared() {
            if let Ok(b) = b.try_to::<Aabb>() {
                let (p, s) = (b.position, b.size);
                packed_boxes.extend([p.x, p.y, p.z, s.x, s.y, s.z]);
            }
        }
        let mut packed_planes = Vec::with_capacity(planes.len() * 4);
        for p in crate::any_dict::array(planes).iter_shared() {
            if let Ok(p) = p.try_to::<Plane>() {
                let n = p.normal;
                packed_planes.extend([n.x, n.y, n.z, p.d]);
            }
        }
        self.set_flat_world(
            floor_y,
            PackedFloat32Array::from(&packed_boxes[..]),
            PackedFloat32Array::from(&packed_planes[..]),
        );
    }

    /// Back to the physics space after [`GSSimFpsBody::set_flat_world`].
    #[func]
    fn clear_flat_world(&mut self) {
        crate::calls::hit("GSSimFpsBody.clear_flat_world");
        self.set_trace_world(None);
    }

    /// The map's collision mirror in place of a physics space: every sweep, rest query, overlap
    /// and ray is answered from the mirror's pieces ([`gs_sim_motor::mirror_world`]) with the
    /// engine's `cast_motion` and `get_rest_info` rules. Every body given the same mirror shares
    /// one world. The mirror must be built first; `clear_flat_world` goes back to the space.
    #[func]
    fn set_trace_mirror(&mut self, mut mirror: Gd<GSSimTraceMirror>) {
        crate::calls::hit("GSSimFpsBody.set_trace_mirror");
        let world = mirror.bind_mut().motor_world();
        self.set_trace_world(Some(world));
    }

    /// A parity audit: every query the physics space answers is also asked of `mirror`'s
    /// collision model with the same capsule and mask, and disagreements are counted
    /// (`trace_audit`). The space keeps answering, so the motor runs exactly as without it.
    #[func]
    fn set_trace_audit(&mut self, mirror: Gd<GSSimTraceMirror>) {
        crate::calls::hit("GSSimFpsBody.set_trace_audit");
        let world = Arc::new(MirrorWorld::new(mirror.bind().mirror()));
        self.space.inner.audit = Some(Box::new(Audit::new(world)));
    }

    /// The audit's counts (`casts`, `cast_diff`, `rests`, `rest_presence`, `rest_normal`,
    /// `rest_depth`, `overlaps`, `overlap_diff`) and its first disagreements (`first`); empty
    /// without `set_trace_audit`.
    #[func]
    fn trace_audit(&self) -> VarDictionary {
        crate::calls::hit("GSSimFpsBody.trace_audit");
        let mut d = VarDictionary::new();
        let Some(a) = &self.space.inner.audit else {
            return d;
        };
        let s = &a.stats;
        for (k, v) in [
            ("casts", s.casts),
            ("cast_diff", s.cast_diff),
            ("rests", s.rests),
            ("rest_presence", s.rest_presence),
            ("rest_normal", s.rest_normal),
            ("rest_depth", s.rest_depth),
            ("overlaps", s.overlaps),
            ("overlap_diff", s.overlap_diff),
        ] {
            d.set(k, &(v as i64).to_variant());
        }
        let first: PackedStringArray = s.first.iter().map(|l| GString::from(l.as_str())).collect();
        d.set("first", &first.to_variant());
        d
    }

    /// Whether a trace world (flat or collision model) answers in place of the physics space.
    #[func]
    fn has_trace_world(&self) -> bool {
        crate::calls::hit("GSSimFpsBody.has_trace_world");
        self.body.has_world()
    }

    /// Whether a motor tick may answer a repeated rest query from memory (`GSFpsBody.perf_caches`).
    #[func]
    pub(crate) fn set_perf_caches(&mut self, on: bool) {
        crate::calls::hit("GSSimFpsBody.set_perf_caches");
        self.body.perf_caches = on;
    }

    /// Nothing this body queries moves between ticks (`GSFpsMotor.static_world`): a rest query
    /// at the spot the last tick began with is answered from memory. Off by default.
    #[func]
    fn set_static_world(&mut self, on: bool) {
        crate::calls::hit("GSSimFpsBody.set_static_world");
        self.body.set_static_world(on);
    }

    /// What `owner` (`GSFpsPhysicsBody`) has not yet sent this body: the static-world flag, the
    /// refused ground colliders and the trace mirror (none: back to the physics space).
    #[func]
    pub(crate) fn send_pending(&mut self, mut owner: Gd<Object>) {
        crate::calls::hit("GSSimFpsBody.send_pending");
        if !owner.get("_static_world_sent").booleanize() {
            owner.set("_static_world_sent", &true.to_variant());
            self.body
                .set_static_world(owner.get("_static_world").booleanize());
        }
        if !owner.get("_refused_sent").booleanize() {
            owner.set("_refused_sent", &true.to_variant());
            if let Ok(refused) = owner.get("_refused").try_to::<AnyDictionary>() {
                for id in crate::any_dict::read(refused).keys_array().iter_shared() {
                    if let Ok(id) = id.try_to::<i64>() {
                        self.body.refuse(id, true);
                    }
                }
            }
        }
        if !owner.get("_trace_world_sent").booleanize() {
            owner.set("_trace_world_sent", &true.to_variant());
            match owner.get("_trace_world").try_to::<Gd<GSSimTraceMirror>>() {
                Ok(mut mirror) => {
                    let world = mirror.bind_mut().motor_world();
                    self.set_trace_world(Some(world));
                }
                Err(_) => self.set_trace_world(None),
            }
        }
    }

    /// Collider `id` cannot be stood on (`on`), however flat: its surface is not standable.
    #[func]
    pub(crate) fn refuse_ground(&mut self, id: i64, on: bool) {
        crate::calls::hit("GSSimFpsBody.refuse_ground");
        self.body.refuse(id, on);
    }

    #[func]
    pub(crate) fn begin_tick(&mut self) {
        crate::calls::hit("GSSimFpsBody.begin_tick");
        self.body.begin_tick();
    }

    #[func]
    pub(crate) fn end_tick(&mut self) {
        crate::calls::hit("GSSimFpsBody.end_tick");
        self.body.end_tick();
    }

    /// `GSFpsPhysicsBody.sweep`.
    #[func]
    pub(crate) fn sweep(
        &mut self,
        from: Vector3,
        motion: Vector3,
        height: f64,
        radius: f64,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.sweep");
        let m = Masks {
            collision: collision_mask,
            pass_out: pass_out_mask,
        };
        let h = self
            .body
            .sweep(&mut self.space, mv(from), mv(motion), height, radius, m);
        packed(&h)
    }

    /// `GSFpsPhysicsBody.rest_contact`.
    #[func]
    pub(crate) fn rest_contact(
        &mut self,
        at: Vector3,
        height: f64,
        radius: f64,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.rest_contact");
        let m = Masks {
            collision: collision_mask,
            pass_out: pass_out_mask,
        };
        let h = self
            .body
            .rest_contact(&mut self.space, mv(at), height, radius, m);
        packed(&h)
    }

    /// `GSFpsPhysicsBody.overlaps`.
    #[func]
    pub(crate) fn overlaps(
        &mut self,
        at: Vector3,
        height: f64,
        radius: f64,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> bool {
        crate::calls::hit("GSSimFpsBody.overlaps");
        self.crouch_overlaps(mv(at), height, radius, collision_mask, pass_out_mask)
    }

    /// `GSFpsMotor._move` (mode 0, `flag` = walking) or `move_and_slide` (mode 1, `flag` = step),
    /// against the map and, when `has_hulls`, the boxes in `hulls` (`GSFpsHullBody`).
    /// `tun` is `[max_slide_iterations, crease_slide, skin_width, max_slide_planes, step_height,
    /// radius, max_slope_radians]`. Returns `[px, py, pz, vx, vy, vz, travelled, flags,
    /// crease_legs, split_legs, world_touches, hull_blocks, hull_stops]`, flags being
    /// blocked | ran_out << 1 | stopped_on_duplicate << 2 | met_steep_face << 3.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn move_slide(
        &mut self,
        from: Vector3,
        velocity: Vector3,
        motion: Vector3,
        height: f64,
        mode: i64,
        flag: bool,
        tun: PackedFloat64Array,
        has_hulls: bool,
        hulls: VarArray,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.move_slide");
        if tun.len() < 7 {
            return PackedFloat64Array::new();
        }
        self.boxes.clear();
        if has_hulls {
            for v in hulls.iter_shared() {
                let b = v.try_to::<Aabb>().unwrap_or_default();
                self.boxes.push(SlideBox {
                    pos: mv(b.position),
                    size: mv(b.size),
                });
            }
        }
        self.slide(
            from,
            velocity,
            motion,
            height,
            mode,
            flag,
            &tun,
            has_hulls,
            collision_mask,
            pass_out_mask,
        )
    }

    /// [`Self::move_slide`] from the feet `from` with the boxes of the hull world ([`Self::set_hull_world`])
    /// as this body's own turn sees them ([`GSSimHullWorld::fill_in_turn`]); empty when it has no answer
    /// (no world, the loop is not running, a lag-compensated mover): the script gathers.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn move_slide_world(
        &mut self,
        from: Vector3,
        velocity: Vector3,
        motion: Vector3,
        height: f64,
        mode: i64,
        flag: bool,
        tun: PackedFloat64Array,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.move_slide_world");
        if tun.len() < 7 {
            return PackedFloat64Array::new();
        }
        let Some((world, slot)) = self.world.as_mut() else {
            return PackedFloat64Array::new();
        };
        if !world
            .bind_mut()
            .fill_in_turn(*slot, mv(from), &mut self.boxes)
        {
            return PackedFloat64Array::new();
        }
        self.slide(
            from,
            velocity,
            motion,
            height,
            mode,
            flag,
            &tun,
            true,
            collision_mask,
            pass_out_mask,
        )
    }

    /// The hull world hulls mode 3 gathers from and this body's slot in it; null for none.
    #[func]
    pub(crate) fn set_hull_world(&mut self, world: Option<Gd<GSSimHullWorld>>, slot: i64) {
        crate::calls::hit("GSSimFpsBody.set_hull_world");
        self.world = world.map(|w| (w, slot));
    }

    /// Fills the hull boxes: `hulls_mode` 0 none, 1 the boxes in `hulls`, 2 the ones the last call
    /// took (the hull body gathers once a tick, so the second half of a tick need not send them),
    /// 3 the hull world's for a mover standing at `me` ([`GSSimHullWorld`]). `None` when mode 3
    /// has no answer (no world, the loop is not running, a lag-compensated mover): the caller
    /// answers empty and the script gathers.
    fn take_hulls(&mut self, hulls_mode: i64, hulls: &VarArray, me: V3) -> Option<bool> {
        Some(match hulls_mode {
            1 => {
                self.boxes.clear();
                for v in hulls.iter_shared() {
                    let b = v.try_to::<Aabb>().unwrap_or_default();
                    self.boxes.push(SlideBox {
                        pos: mv(b.position),
                        size: mv(b.size),
                    });
                }
                true
            }
            2 => true,
            3 => {
                let (w, slot) = self.world.as_mut()?;
                let slot = *slot;
                if !w.bind_mut().fill(slot, me, false, &mut self.boxes) {
                    return None;
                }
                true
            }
            _ => false,
        })
    }

    /// The start of a motor tick (`GSFpsMotor._simulate` from `_depenetrate` to the start
    /// ground check), for a plain GROUND or AIR walker without surfaces. `state` is the state
    /// block (see `tick_out`) then `[rest_ok, rest_px, rest_py, rest_pz]`, `tun` the tick
    /// tunables. Flags: start_settled | reused << 1 | surface_cleared << 2.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn motor_pre(
        &mut self,
        state: PackedFloat64Array,
        tun: PackedFloat64Array,
        hulls_mode: i64,
        hulls: VarArray,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.motor_pre");
        let (sp, tp) = (state.as_slice(), tun.as_slice());
        if sp.len() < STATE_LEN + 4 || tp.len() < TICK_TUN_LEN {
            return PackedFloat64Array::new();
        }
        let t = slide_tun(tp, self.math_checks);
        let tt = tick_tun(tp);
        let Some(has_hulls) = self.take_hulls(hulls_mode, &hulls, v3(sp, 0)) else {
            return PackedFloat64Array::new();
        };
        let m = Masks {
            collision: collision_mask,
            pass_out: pass_out_mask,
        };
        let boxes = if has_hulls {
            Some(&self.boxes[..])
        } else {
            None
        };
        let mut s = read_state(sp);
        let rest_ok = sp[STATE_LEN] != 0.0;
        let rest_position = v3(sp, STATE_LEN + 1);
        let mut c = TickCounters::default();
        let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
        let out = tick::pre(&mut mover, &mut s, &tt, rest_ok, rest_position, &mut c);
        let flags =
            out.start_settled as i64 | (out.reused as i64) << 1 | (s.surface_cleared as i64) << 2;
        tick_out(&s, flags, &c, &mover.counters)
    }

    /// The rest of a motor tick after the script's jump, wall and slide moves: friction, the wish
    /// move, the push or gravity and wall slide, the clamp, the slide and the end ground check.
    /// `state` is the state block then `[delta, flags, move_x, move_y, yaw, speed_base,
    /// effect_max_speed, surface_max_speed_scale, friction_base, surface_friction,
    /// effect_friction, ground_accel, air_accel, push x y z, gravity, start px py pz, start vx vy
    /// vz]`, flags being jumped | sliding << 1 | deny_move << 2 | wall_slide_ok << 3 |
    /// start_settled << 4. Out flags: surface_cleared << 2 | stamp << 3 | nonfinite << 4.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn motor_post(
        &mut self,
        state: PackedFloat64Array,
        tun: PackedFloat64Array,
        hulls_mode: i64,
        hulls: VarArray,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.motor_post");
        let (sp, tp) = (state.as_slice(), tun.as_slice());
        if sp.len() < STATE_LEN + 23 || tp.len() < TICK_TUN_LEN {
            return PackedFloat64Array::new();
        }
        let t = slide_tun(tp, self.math_checks);
        let tt = tick_tun(tp);
        let Some(has_hulls) = self.take_hulls(hulls_mode, &hulls, v3(sp, 0)) else {
            return PackedFloat64Array::new();
        };
        let m = Masks {
            collision: collision_mask,
            pass_out: pass_out_mask,
        };
        let boxes = if has_hulls {
            Some(&self.boxes[..])
        } else {
            None
        };
        let mut s = read_state(sp);
        let q = &sp[STATE_LEN..];
        let f = q[1] as i64;
        let p = Post {
            delta: q[0],
            jumped: f & 1 != 0,
            sliding: f & 2 != 0,
            deny_move: f & 4 != 0,
            wall_slide_ok: f & 8 != 0,
            start_settled: f & 16 != 0,
            move_x: q[2],
            move_y: q[3],
            yaw: q[4],
            speed_base: q[5],
            effect_max_speed: q[6],
            surface_max_speed_scale: q[7] * wet_scale(&mut self.space, s.position, collision_mask),
            friction_base: q[8],
            surface_friction: q[9],
            effect_friction: q[10],
            ground_accel: q[11],
            air_accel: q[12],
            push: v3(q, 13),
            gravity: q[16],
            start_position: v3(q, 17),
            start_velocity: v3(q, 20),
            wall_running: false,
            wall_run_gravity: 0.0,
        };
        let mut c = TickCounters::default();
        let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
        let out = tick::post(&mut mover, &mut s, &tt, &p, &mut c);
        let flags =
            (s.surface_cleared as i64) << 2 | (out.stamp as i64) << 3 | (out.nonfinite as i64) << 4;
        tick_out(&s, flags, &c, &mover.counters)
    }

    /// A whole motor tick from `_depenetrate` to the end ground check (see `gs_sim_motor::full`).
    /// `state` is the state block then the inputs and timers `full_in` reads, `tun` the tick
    /// tunables then `full_tun`'s. Answers `tick_out`, then the timers in `full_in`'s order,
    /// `view_turn`, and the slide, launch, dash, wall run and wall jump counts.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn motor_tick(
        &mut self,
        state: PackedFloat64Array,
        tun: PackedFloat64Array,
        hulls_mode: i64,
        hulls: VarArray,
        collision_mask: i64,
        pass_out_mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsBody.motor_tick");
        let mut o = Vec::with_capacity(TICK_OUT_LEN);
        if !self.tick_into(
            state.as_slice(),
            tun.as_slice(),
            hulls_mode,
            &hulls,
            collision_mask,
            pass_out_mask,
            0,
            &mut o,
        ) {
            return PackedFloat64Array::new();
        }
        PackedFloat64Array::from(&o[..])
    }

    /// Whether `motor_tick` (and `GSSimMotorBatch.run_rows`) starts a wall run after a wall jump
    /// in the same air at `_run_speed`'s speed, so the script need not run those ticks itself.
    #[func]
    fn runs_after_wall_jump() -> bool {
        crate::calls::hit("GSSimFpsBody.runs_after_wall_jump");
        true
    }

    /// Whether `motor_tick` (and the batch's runs) apply `GSFpsMotor._apply_friction`'s edge
    /// friction from the tun's three values at [`EDGE_TUN_AT`], so the script may send a motor with
    /// `edge_friction` above 1 native.
    #[func]
    fn has_edge_friction() -> bool {
        crate::calls::hit("GSSimFpsBody.has_edge_friction");
        true
    }

    /// Whether `motor_tick` (and the batch's runs) run `GSFpsSwimMode._simulate` from a swim tail
    /// at [`SWIM_TUN_AT`] when the state is in the tail's mode, so the script may send a swimmer native.
    #[func]
    fn has_swim() -> bool {
        crate::calls::hit("GSSimFpsBody.has_swim");
        true
    }

    /// Whether [`Self::motor_tick`] also runs a ladder climber's tick (`GSFpsLadderMode`) from the
    /// tail (kind 2, [`ladder::LadderTun`]) at [`SWIM_TUN_AT`] when the state is in the tail's mode.
    #[func]
    fn has_ladder() -> bool {
        crate::calls::hit("GSSimFpsBody.has_ladder");
        true
    }

    /// Whether [`Self::motor_tick`] also runs a glider's tick (a game's parachute mode) from the
    /// tail (kind 3, [`glide::GlideTun`]) at [`SWIM_TUN_AT`] when the state is in the tail's mode.
    #[func]
    fn has_glide() -> bool {
        crate::calls::hit("GSSimFpsBody.has_glide");
        true
    }

    /// Times every engine query and every `motor_tick` from now on (all bodies), for a profile run.
    #[func]
    fn set_profile(on: bool) {
        crate::calls::hit("GSSimFpsBody.set_profile");
        let was = PROFILE.swap(on, Ordering::Relaxed);
        if was && !on {
            godot_print!("{}", sites_line());
        }
    }

    /// The per-call-site split of the profiled queries, as `set_profile(false)` prints it.
    #[func]
    fn profile_sites() -> GString {
        crate::calls::hit("GSSimFpsBody.profile_sites");
        GString::from(sites_line().as_str())
    }

    /// Per slot the count then the microseconds since the last reset: cast, rest, overlap, ray,
    /// then whole `motor_tick` calls. The tick less the four queries is the motor's own work and
    /// the engine call boundary.
    #[func]
    fn profile_counters() -> PackedInt64Array {
        crate::calls::hit("GSSimFpsBody.profile_counters");
        (0..PROF.len())
            .map(|i| {
                let v = PROF[i].load(Ordering::Relaxed) as i64;
                if i % 2 == 1 { v / 1000 } else { v }
            })
            .collect()
    }

    #[func]
    fn reset_profile() {
        crate::calls::hit("GSSimFpsBody.reset_profile");
        for p in PROF.iter().chain(SITES.iter()) {
            p.store(0, Ordering::Relaxed);
        }
    }

    /// Queries counted as the script counts them; the script resets it each tick.
    #[func]
    pub(crate) fn query_count(&self) -> i64 {
        crate::calls::hit("GSSimFpsBody.query_count");
        self.body.query_count
    }

    #[func]
    fn set_query_count(&mut self, n: i64) {
        crate::calls::hit("GSSimFpsBody.set_query_count");
        self.body.query_count = n;
    }

    #[func]
    fn flipped_normals(&self) -> i64 {
        crate::calls::hit("GSSimFpsBody.flipped_normals");
        self.body.flipped_normals
    }

    #[func]
    fn static_memo_hits(&self) -> i64 {
        crate::calls::hit("GSSimFpsBody.static_memo_hits");
        self.body.static_memo_hits
    }

    #[func]
    fn rest_memo_hits(&self) -> i64 {
        crate::calls::hit("GSSimFpsBody.rest_memo_hits");
        self.body.rest_memo_hits
    }

    /// Engine rests and casts a native tick answered from its own earlier identical query.
    #[func]
    fn query_memo_hits(&self) -> i64 {
        crate::calls::hit("GSSimFpsBody.query_memo_hits");
        (self.space.hits[0] + self.space.hits[1]) as i64
    }
}

/// Values in a whole tick's input row: the state block then `full_in`'s.
pub(crate) const TICK_IN_LEN: usize = STATE_LEN + FULL_IN_LEN;
/// Values a whole tick answers: `tick_out`, the timers, `view_turn` and the move counts.
pub(crate) const TICK_OUT_LEN: usize = 45;

impl GSSimFpsBody {
    /// `motor_tick` on slices, its answer appended to `o`; false (nothing appended) where
    /// `motor_tick` answers empty. One body for the single call and [`crate::batch`]'s. `timers`
    /// bit 0: the input's timers are the ones before this tick and [`full::advance_timers`] moves
    /// them first, bit 1 with the tick started on the ground.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_into(
        &mut self,
        sp: &[f64],
        tp: &[f64],
        hulls_mode: i64,
        hulls: &VarArray,
        collision_mask: i64,
        pass_out_mask: i64,
        timers: i64,
        o: &mut Vec<f64>,
    ) -> bool {
        let Some(has_hulls) = self.take_hulls(hulls_mode, hulls, v3(sp, 0)) else {
            return false;
        };
        let masks = (collision_mask, pass_out_mask);
        self.tick_gathered(sp, tp, has_hulls, masks, timers, o)
    }

    /// [`Self::take_hulls`] for a row starting at `sp`'s position in its hull world: whether the
    /// row has hulls, `None` where it cannot tick.
    pub(crate) fn gather(&mut self, hulls_mode: i64, sp: &[f64]) -> Option<bool> {
        self.take_hulls(hulls_mode, &VarArray::new(), v3(sp, 0))
    }

    /// The boxes last gathered.
    pub(crate) fn gathered(&self) -> &[SlideBox] {
        &self.boxes
    }

    /// [`Self::tick_into`] on the boxes last gathered. `masks`: collision, pass out.
    pub(crate) fn tick_gathered(
        &mut self,
        sp: &[f64],
        tp: &[f64],
        has_hulls: bool,
        masks: (i64, i64),
        timers: i64,
        o: &mut Vec<f64>,
    ) -> bool {
        let at = prof_start();
        if sp.len() < STATE_LEN + FULL_IN_LEN || tp.len() < TICK_TUN_LEN + FULL_TUN_LEN {
            return false;
        }
        let t = slide_tun(tp, self.math_checks);
        let tt = tick_tun(tp);
        let ft = full_tun(tp);
        let m = Masks {
            collision: masks.0,
            pass_out: masks.1,
        };
        let boxes = if has_hulls {
            Some(&self.boxes[..])
        } else {
            None
        };
        let mut s = read_state(sp);
        let (mut inp, mut mv) = full_in(sp);
        inp.surface_max_speed_scale *= wet_scale(&mut self.space, s.position, m.collision);
        if timers & 1 != 0 {
            full::advance_timers(&mut mv, &mut inp, &ft, timers & 2 != 0);
        }
        let mut c = TickCounters::default();
        let mut mc = MoveCounters::default();
        if let Some(st) = tp.get(SWIM_TUN_AT..).and_then(SwimTun::read)
            && st.mode_id == s.mode
        {
            // A swimmer's whole tick (`GSFpsSwimMode._simulate`): no rest, no crouch, the timers
            // and wall normal as they came, no view turn and no move counted.
            if self.body.perf_caches {
                self.space.open();
            }
            let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
            let ran_out = swim::tick(
                &mut mover,
                &mut s,
                &st,
                inp.yaw,
                inp.buttons,
                inp.move_x,
                inp.move_y,
                inp.delta,
            );
            mover.space.close();
            c.stuck = ran_out as i64;
            o.extend_from_slice(&tick_vals(&s, 0, &c, &mover.counters));
            push_clocks(o, &mv);
            o.extend_from_slice(&[0.0; 6]);
            prof_end(PROF_TICK, at);
            return true;
        }
        if let Some(lt) = tp.get(SWIM_TUN_AT..).and_then(LadderTun::read)
            && lt.mode_id == s.mode
        {
            // A climber's whole tick (`GSFpsLadderMode._simulate`): no rest, no crouch, the timers
            // and wall normal as they came, no view turn and no move counted; the ground check at
            // the foot may clear the surface.
            if self.body.perf_caches {
                self.space.open();
            }
            let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
            let ran_out = ladder::tick(
                &mut mover,
                &mut s,
                &lt,
                &tt,
                &mut c,
                inp.yaw,
                inp.buttons,
                inp.move_x,
                inp.move_y,
                inp.delta,
            );
            mover.space.close();
            c.stuck += ran_out as i64;
            let flags = (s.surface_cleared as i64) << 2;
            o.extend_from_slice(&tick_vals(&s, flags, &c, &mover.counters));
            push_clocks(o, &mv);
            o.extend_from_slice(&[0.0; 6]);
            prof_end(PROF_TICK, at);
            return true;
        }
        if let Some(gt) = tp.get(SWIM_TUN_AT..).and_then(GlideTun::read)
            && gt.mode_id == s.mode
        {
            // A glider's whole tick: no rest, no crouch, the timers and wall normal as they came;
            // the ground check may clear the surface.
            if self.body.perf_caches {
                self.space.open();
            }
            let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
            let ran_out = glide::tick(
                &mut mover,
                &mut s,
                &gt,
                &tt,
                &mut c,
                inp.yaw,
                inp.buttons,
                inp.move_x,
                inp.move_y,
                inp.delta,
            );
            mover.space.close();
            c.stuck += ran_out as i64;
            let flags = (s.surface_cleared as i64) << 2;
            o.extend_from_slice(&tick_vals(&s, flags, &c, &mover.counters));
            push_clocks(o, &mv);
            o.extend_from_slice(&[0.0; 6]);
            prof_end(PROF_TICK, at);
            return true;
        }
        // No script runs inside this call, so nothing the space sees can move: an identical
        // engine query within it has the same answer. Behind `perf_caches` like the rest memo.
        if self.body.perf_caches {
            self.space.open();
        }
        let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
        let out = full::tick(&mut mover, &mut s, &tt, &ft, &inp, &mut mv, &mut c, &mut mc);
        mover.space.close();
        let flags = out.pre.start_settled as i64
            | (out.pre.reused as i64) << 1
            | (s.surface_cleared as i64) << 2
            | (out.post.stamp as i64) << 3
            | (out.post.nonfinite as i64) << 4;
        o.extend_from_slice(&tick_vals(&s, flags, &c, &mover.counters));
        push_clocks(o, &mv);
        o.extend_from_slice(&[
            out.view_turn,
            mc.slides as f64,
            mc.launches as f64,
            mc.dashes as f64,
            mc.wall_runs as f64,
            mc.wall_jumps as f64,
        ]);
        prof_end(PROF_TICK, at);
        true
    }

    /// The map's volumes on a player that has moved ([`Places::act`]), with the row's own full tun. `hulls` are
    /// the boxes of hulls mode 1.
    pub(crate) fn visit(
        &mut self,
        places: &Places,
        s: &mut State,
        mut v: Visit,
        tp: &[f64],
        ask: &Ask,
        hulls: &VarArray,
    ) -> Option<Visited> {
        if tp.len() < TICK_TUN_LEN {
            return None;
        }
        if places.is_empty() {
            return Some(Visited::default());
        }
        let t = slide_tun(tp, self.math_checks);
        v.radius = t.radius;
        let has_hulls = self.take_hulls(ask.hulls, hulls, s.position)?;
        let m = Masks {
            collision: ask.collision,
            pass_out: ask.pass_out,
        };
        let boxes = has_hulls.then_some(&self.boxes[..]);
        if self.body.perf_caches {
            self.space.open();
        }
        let mut mover = Mover::new(&mut self.body, &mut self.space, m, boxes, t);
        let out = places.act(&mut mover, s, &v);
        mover.space.close();
        Some(out)
    }

    /// The hull world this body gathers from and its slot in it.
    pub(crate) fn hull_world(&self) -> Option<(Gd<GSSimHullWorld>, i64)> {
        self.world.clone()
    }
}
