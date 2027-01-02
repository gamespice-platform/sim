//! `GSSimShotCrowd`: the shots of every watched shooter in one place. One call a shot draws all of it: the flash and
//! its light, the ray, the streak, the impact and its mark. One call a frame ages every shooter's effects.

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

use godot::builtin::math::ApproxEq;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::light_3d::Param;
use godot::classes::{
    Material, Mesh, MeshInstance3D, OmniLight3D, PhysicsDirectSpaceState3D,
    PhysicsRayQueryParameters3D,
};
use godot::global::randf;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::effects::{Draw, Effect, Kind, Mark, distance_scale, mark};
use gs_sim_present::shot;

mod limits;
mod own;
mod used;

use crate::shot_effects::{muzzle as muzzle_of, ribbon};
#[cfg(feature = "audio")]
use crate::shot_impacts::{Heard, Impacts};

/// How many bodies the ray may pass when the game says where a body is hit.
const PASSES: usize = 8;
/// How far behind the muzzle a flash light's own shooter stands clear of a wall, metres.
const GUN_LENGTH: f32 = 1.0;
/// How long a flash and its light last, seconds.
const FLASH_LIFE: f64 = 0.05;
/// Idle quads each look keeps through a trim.
const FLOOR: usize = 8;

/// What a quad is drawn with: an index into the materials of `set_looks`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Flash,
    Petal,
    Tracer,
    Spark,
    Puff,
    Hit,
    Mist,
    Mark,
    /// The core and the petals of a flash drawn through its own gun.
    NearFlash,
    NearPetal,
    /// A rocket's backblast, in three greys.
    Blast,
    BlastMid,
    BlastDark,
    Beam,
    BeamGlow,
    BeamHit,
    Rail,
}

const LOOKS: usize = 17;
/// The looks every shot draws with; [`GSSimShotCrowd::warm`] builds the rest a couple at a time.
const COMMON: usize = 8;
const ALL_LOOKS: [Look; LOOKS] = [
    Look::Flash,
    Look::Petal,
    Look::Tracer,
    Look::Spark,
    Look::Puff,
    Look::Hit,
    Look::Mist,
    Look::Mark,
    Look::NearFlash,
    Look::NearPetal,
    Look::Blast,
    Look::BlastMid,
    Look::BlastDark,
    Look::Beam,
    Look::BeamGlow,
    Look::BeamHit,
    Look::Rail,
];

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

fn cols(c: [Vec3; 3]) -> Basis {
    Basis::from_cols(g(c[0]), g(c[1]), g(c[2]))
}

/// One look's quads: the idle ones, and the most in use since the last trim.
#[derive(Default)]
struct Shelf {
    idle: Vec<Gd<MeshInstance3D>>,
    busy: usize,
    peak: usize,
}

enum Body {
    Quad(Look, Gd<MeshInstance3D>),
    Lamp(Gd<OmniLight3D>),
}

/// What a piece rides: a gun's carrier, or a view that answers its muzzle now.
enum Seat {
    Gun(Gd<Node3D>),
    /// The answer is kept for the pass it was asked in, so a shot's pieces ask once a frame.
    View(Callable, Cell<(u64, Option<Transform3D>)>),
}

impl Seat {
    fn now(&self, pass: u64) -> Option<Transform3D> {
        match self {
            Seat::Gun(carrier) => (carrier.is_instance_valid() && carrier.is_inside_tree())
                .then(|| carrier.get_global_transform()),
            Seat::View(follow, seen) => {
                let (at, kept) = seen.get();
                if at == pass {
                    return kept;
                }
                let now = muzzle_of(follow).filter(|t| t.is_finite());
                seen.set((pass, now));
                now
            }
        }
    }
}

/// How a shot's pieces ride: the seat, the barrel as the seat sees it, and the way from the world onto the seat.
#[derive(Clone)]
struct Mount {
    seat: Rc<Seat>,
    on: Transform3D,
    onto: Transform3D,
}

/// How a riding piece moves with its seat.
enum Hold {
    /// Its place on the seat.
    At(Transform3D),
    /// A tracer: its tail stays on the muzzle.
    Tail,
    /// A ribbon from the muzzle to a point, this wide.
    Ribbon(Vector3, f32),
}

struct Ride {
    seat: Rc<Seat>,
    hold: Hold,
    /// The scale a flash's core is drawn at, or `None` for a piece that keeps its place's.
    scale: Option<f32>,
    /// The pack's flash riding along, and its place on the seat.
    pack: Option<(Gd<Node3D>, Transform3D)>,
}

impl Ride {
    fn at(mount: &Mount, at: Transform3D) -> Self {
        Self {
            seat: mount.seat.clone(),
            hold: Hold::At(mount.onto * at),
            scale: None,
            pack: None,
        }
    }
}

struct Row {
    owner: i64,
    body: Body,
    fx: Effect,
    ride: Option<Ride>,
}

struct Scar {
    owner: i64,
    node: Gd<MeshInstance3D>,
    born: f64,
}

/// A ray's hit as the impact reads it.
struct Found {
    at: Vector3,
    normal: Vector3,
    collider: Option<Gd<Node>>,
    shape: i64,
}

/// The numbers of one shot, from the packed arrays.
struct Rules {
    live_cap: usize,
    mark_cap: usize,
    reach: f64,
    light_scale: f64,
    light_cap: usize,
    light_distance: f64,
    fx_distance: f64,
    clear: f64,
    mask: u32,
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimShotCrowd {
    host: Option<Gd<Node>>,
    quad: Option<Gd<Mesh>>,
    streak: Option<Gd<Mesh>>,
    materials: Vec<Option<Gd<Material>>>,
    light_ok: Callable,
    trim_secs: f64,
    window: f64,
    shelves: [Shelf; LOOKS],
    lamps: Vec<Gd<OmniLight3D>>,
    rows: Vec<Row>,
    scars: VecDeque<Scar>,
    clock: f64,
    #[cfg(feature = "audio")]
    impacts: Option<Impacts>,
    limits: limits::Limits,
    pack: used::Pack,
    placing: bool,
    /// Counts the placings, so a view is asked for its muzzle once in each.
    pass: u64,
    /// The visual layer the quads and lights of the shot in hand go on; 0 is the world's.
    layer: u32,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for GSSimShotCrowd {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            host: Default::default(),
            quad: Default::default(),
            streak: Default::default(),
            materials: Default::default(),
            light_ok: Callable::invalid(),
            trim_secs: Default::default(),
            window: Default::default(),
            shelves: Default::default(),
            lamps: Default::default(),
            rows: Default::default(),
            scars: Default::default(),
            clock: Default::default(),
            #[cfg(feature = "audio")]
            impacts: Default::default(),
            limits: Default::default(),
            pack: Default::default(),
            placing: Default::default(),
            pass: 1,
            layer: 0,
            base,
        }
    }
}

#[godot_api]
impl GSSimShotCrowd {
    /// What the crowd draws with: its quads and lights become children of [param host], drawn with [param quad] (a
    /// streak: [param streak]) and one of [param materials] (flash, petal, tracer, spark, puff, hit, mist, mark; then, for
    /// [method fire], flash and petal through the gun, three backblast greys, beam, beam glow, beam hit glow, rail).
    /// [param light_ok] is asked last before a flash light is lit. Idle quads over the last [param trim_secs]' need are
    /// freed; 0 keeps them.
    #[func]
    pub(crate) fn set_looks(
        &mut self,
        host: Gd<Node>,
        quad: Gd<Mesh>,
        streak: Gd<Mesh>,
        materials: VarArray,
        light_ok: Callable,
        trim_secs: f64,
    ) {
        crate::calls::hit("GSSimShotCrowd.set_looks");
        self.host = Some(host);
        self.quad = Some(quad);
        self.streak = Some(streak);
        self.materials = materials
            .iter_shared()
            .map(|m| m.try_to::<Gd<Material>>().ok())
            .collect();
        self.light_ok = light_ok;
        self.trim_secs = trim_secs;
    }

    /// The sounds of landed shots play here from now on, on the shooter's own `_voices`: [param variants] answers a stock
    /// sound's recordings once per name, [param lookup] is `GSAudioStock.surface_of` (invalid: no surfaces), [param copy]
    /// answers a recording's decoded copy, which plays [param headroom_db] louder.
    #[cfg(feature = "audio")]
    #[func]
    pub(crate) fn set_impacts(
        &mut self,
        variants: Callable,
        lookup: Callable,
        copy: Callable,
        headroom_db: f64,
    ) {
        crate::calls::hit("GSSimShotCrowd.set_impacts");
        let lookup = lookup.is_valid().then_some(lookup);
        self.impacts = Some(Impacts::new(variants, lookup, copy, headroom_db));
    }

    /// Builds idle quads up to [param quads] of each look and flash lights up to [param lights], so a crowd's first shots
    /// create nothing.
    #[func]
    pub(crate) fn warm(&mut self, quads: i64, lights: i64) {
        crate::calls::hit("GSSimShotCrowd.warm");
        for look in ALL_LOOKS {
            let index = look as usize;
            if index >= COMMON && !matches!(self.materials.get(index), Some(Some(_))) {
                continue;
            }
            let have = self.shelves[index].idle.len();
            let need = quads.max(0) as usize;
            for _ in have..if index < COMMON { need } else { need.min(2) } {
                let Some(mut node) = self.build_quad(look) else {
                    return;
                };
                node.set_visible(false);
                self.shelves[look as usize].idle.push(node);
            }
        }
        for _ in self.lamps.len()..lights.max(0) as usize {
            let Some(mut lamp) = self.build_lamp() else {
                return;
            };
            lamp.set_visible(false);
            self.lamps.push(lamp);
        }
    }

    /// Draws one shot of [param owner] from [param muzzle] along [param direction]. [param flash_size] of 0 draws no
    /// flash. [param flash]: light, the class's size, light reach, petals, petal length, petal life, petal hold, 1 for a
    /// sniper. [param round]: tracer width, tracer length, hit scale. [param rules]: live effects, marks, reach, light
    /// scale, lights (0 = none), light distance, impact distance, the clear way past the camera, collision mask; then, for
    /// the impact to be heard (see [method set_impacts]): decibels, how far it is heard (0 anywhere), voices, 1 where a
    /// voice start is slow. The pieces riding a gun place themselves once the guns are posed.
    /// [param body_trace] set, the ray passes characters and it decides them. The flash rides [param carrier], whose
    /// barrel is at [param barrel] now, and [param pack] (a flash already placed) with it.
    /// Returns empty for no impact, else [position, on a body, collider, shape, drawn].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn shot(
        &mut self,
        owner: Gd<Node3D>,
        muzzle: Transform3D,
        direction: Vector3,
        flash_size: f64,
        flash: PackedFloat64Array,
        round: PackedFloat64Array,
        rules: PackedFloat64Array,
        exclude: Array<Rid>,
        body_trace: Callable,
        carrier: Option<Gd<Node3D>>,
        barrel: Transform3D,
        pack: Option<Gd<Node3D>>,
    ) -> VarArray {
        crate::calls::hit("GSSimShotCrowd.shot");
        let mut out = VarArray::new();
        let numbers = self.numbers(&owner, &rules);
        let (flash, round, r) = (flash.as_slice(), round.as_slice(), numbers.as_slice());
        if flash.len() < 8 || round.len() < 3 || r.len() < 9 || !owner.is_inside_tree() {
            godot_error!("GSSimShotCrowd.shot: short arrays, or a shooter out of the tree");
            return out;
        }
        limits::douse(pack.as_ref());
        let rules = Rules::read(r);
        let id = owner.instance_id().to_i64();
        let eye = self.eye();
        if carrier.is_some() {
            self.place_soon();
        }
        let mut space = owner
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state());
        if flash_size > 0.0 {
            // From the muzzle a piece was drawn on to the barrel the carrier has, as the carrier sees it.
            let mount = carrier.filter(|c| c.is_inside_tree()).map(|c| {
                let on = c.get_global_transform().affine_inverse() * barrel;
                Mount {
                    seat: Rc::new(Seat::Gun(c)),
                    on,
                    onto: on * muzzle.affine_inverse(),
                }
            });
            self.layer = 0;
            self.flash(id, muzzle, flash_size, flash, &rules, mount.as_ref(), pack);
            self.light(id, muzzle, flash_size, flash, &rules, eye, space.as_mut());
        }
        let dir = v(direction).normalized();
        if !g(dir).is_finite() || dir.length_squared() < 0.5 {
            return out;
        }
        let from = v(muzzle.origin);
        let found = space
            .as_mut()
            .and_then(|space| trace(space, muzzle.origin, g(dir), &rules, &exclude, &body_trace));
        let end = found
            .as_ref()
            .map_or(from + dir.scale(rules.reach), |f| v(f.at));
        if !eye.is_some_and(|e| shot::toward_viewer(from, dir, e, rules.clear)) {
            self.tracer(id, from, end, round, rules.live_cap, None);
        }
        let Some(found) = found.filter(|f| f.at.is_finite() && draws(f.collider.as_ref())) else {
            return out;
        };
        let body = is_body(found.collider.as_ref());
        let drew = self.impact(id, &found, body, round[2], &rules, eye);
        self.hear(&owner, &found, body, eye, r);
        out.push(&found.at.to_variant());
        out.push(&body.to_variant());
        out.push(&found.collider.to_variant());
        out.push(&found.shape.to_variant());
        out.push(&drew.to_variant());
        out
    }

    /// Ages every effect and mark by [param delta], a mark living [param mark_life]. Returns -1 with nothing left to
    /// step, else how many pieces ride a gun; those place themselves once the guns are posed.
    #[func]
    pub(crate) fn advance(&mut self, delta: f64, mark_life: f64) -> i64 {
        crate::calls::hit("GSSimShotCrowd.advance");
        let eye = self.eye();
        let mut riding = 0;
        let Self {
            rows,
            shelves,
            lamps,
            ..
        } = self;
        rows.retain_mut(|row| {
            let kept = row.alive() && row.step(delta, eye);
            if kept {
                riding += i64::from(row.ride.is_some());
            } else {
                shelve(shelves, lamps, &mut row.body);
            }
            kept
        });
        self.age_scars(delta, mark_life);
        let surplus = self.trim(delta);
        if self.rows.is_empty() && self.scars.is_empty() && !surplus {
            return -1;
        }
        if riding > 0 {
            self.place_soon();
        }
        riding
    }

    /// Ages what the shooter of instance [param owner] has on screen by [param delta], and nobody else's: for a
    /// shooter stepped by hand between frames.
    #[func]
    pub(crate) fn step(&mut self, owner: i64, delta: f64, mark_life: f64) {
        crate::calls::hit("GSSimShotCrowd.step");
        let eye = self.eye();
        self.pass += 1;
        let pass = self.pass;
        let Self {
            rows,
            shelves,
            lamps,
            scars,
            ..
        } = self;
        rows.retain_mut(|row| {
            if row.owner != owner {
                return true;
            }
            let kept = row.alive() && row.step(delta, eye);
            if kept {
                row.place(pass, eye);
            } else {
                shelve(shelves, lamps, &mut row.body);
            }
            kept
        });
        for scar in scars.iter_mut().filter(|s| s.owner == owner) {
            scar.born -= delta;
        }
        // `age_scars` walks them oldest first.
        scars
            .make_contiguous()
            .sort_by(|a, b| a.born.total_cmp(&b.born));
        self.age_scars(0.0, mark_life);
    }

    /// Puts every piece riding a gun on that gun's muzzle as it is posed now.
    #[func]
    fn place(&mut self) {
        crate::calls::hit("GSSimShotCrowd.place");
        self.placing = false;
        self.pass += 1;
        let (pass, eye) = (self.pass, self.eye());
        for row in &mut self.rows {
            row.place(pass, eye);
        }
    }

    /// The first of [method place]'s two deferrals: the second runs behind the skeletons' own deferred update.
    #[func]
    fn place_behind(&mut self) {
        crate::calls::hit("GSSimShotCrowd.place_behind");
        self.to_gd().call_deferred("place", &[]);
    }

    /// Takes back everything the shooter of instance [param owner] has on screen.
    #[func]
    fn forget(&mut self, owner: i64) {
        crate::calls::hit("GSSimShotCrowd.forget");
        #[cfg(feature = "audio")]
        if let Some(impacts) = &mut self.impacts {
            impacts.forget(owner);
        }
        let Self {
            rows,
            shelves,
            lamps,
            scars,
            ..
        } = self;
        rows.retain_mut(|row| {
            if row.owner == owner {
                shelve(shelves, lamps, &mut row.body);
            }
            row.owner != owner
        });
        scars.retain_mut(|scar| {
            if scar.owner == owner {
                put_back(shelves, Look::Mark, &scar.node);
            }
            scar.owner != owner
        });
    }

    /// How many effects of [param kind] (the kinds of GSSimShotEffects; -1 for all) [param owner] has.
    #[func]
    fn count(&self, owner: i64, kind: i64) -> i64 {
        crate::calls::hit("GSSimShotCrowd.count");
        let of = |r: &&Row| r.owner == owner && (kind < 0 || r.fx.kind == Kind::from_code(kind));
        self.rows.iter().filter(of).count() as i64
    }

    /// How many marks [param owner] has on the world.
    #[func]
    fn mark_count(&self, owner: i64) -> i64 {
        crate::calls::hit("GSSimShotCrowd.mark_count");
        self.scars.iter().filter(|s| s.owner == owner).count() as i64
    }

    /// Start and end of each of [param owner]'s tracers, in pairs.
    #[func]
    fn tracer_ends(&self, owner: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimShotCrowd.tracer_ends");
        self.rows
            .iter()
            .filter(|r| r.owner == owner && r.fx.kind == Kind::Tracer)
            .flat_map(|r| [g(r.fx.from), g(r.fx.to)])
            .collect()
    }

    /// The nodes drawing [param owner]'s effects, then its marks. For a suite.
    #[func]
    fn nodes(&self, owner: i64) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimShotCrowd.nodes");
        let rows = self.rows.iter().filter(|r| r.owner == owner);
        rows.map(|r| match &r.body {
            Body::Quad(_, n) => n.clone().upcast(),
            Body::Lamp(l) => l.clone().upcast(),
        })
        .chain(
            self.scars
                .iter()
                .filter(|s| s.owner == owner)
                .map(|s| s.node.clone().upcast()),
        )
        .collect()
    }
}

impl GSSimShotCrowd {
    /// Has [method place] run once this frame, after the guns are posed.
    fn place_soon(&mut self) {
        if !std::mem::replace(&mut self.placing, true) {
            self.to_gd().call_deferred("place_behind", &[]);
        }
    }

    fn eye(&self) -> Option<Vec3> {
        let host = self.host.as_ref().filter(|h| h.is_instance_valid())?;
        if !host.is_inside_tree() {
            return None;
        }
        let camera = host.get_viewport()?.get_camera_3d()?;
        Some(v(camera.get_global_position()))
    }

    /// A new quad of `look` under the host.
    fn build_quad(&self, look: Look) -> Option<Gd<MeshInstance3D>> {
        let mut host = self.host.clone().filter(|h| h.is_instance_valid())?;
        let mut made = MeshInstance3D::new_alloc();
        let mesh = if look == Look::Tracer {
            &self.streak
        } else {
            &self.quad
        };
        if let Some(mesh) = mesh {
            made.set_mesh(mesh);
        }
        if let Some(Some(material)) = self.materials.get(look as usize) {
            made.set_material_override(material);
        }
        made.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        made.set_as_top_level(true);
        host.add_child(&made);
        Some(made)
    }

    /// A new flash light under the host.
    fn build_lamp(&self) -> Option<Gd<OmniLight3D>> {
        let mut host = self.host.clone().filter(|h| h.is_instance_valid())?;
        let mut lamp = OmniLight3D::new_alloc();
        lamp.set_shadow(false);
        lamp.set_color(Color::from_rgb(1.0, 0.72, 0.38));
        lamp.set_as_top_level(true);
        host.add_child(&lamp);
        Some(lamp)
    }

    /// A quad of `look` at `at`, shown.
    fn quad(&mut self, look: Look, at: Transform3D) -> Option<Gd<MeshInstance3D>> {
        let shelf = &mut self.shelves[look as usize];
        let mut node = None;
        while let Some(idle) = shelf.idle.pop() {
            if idle.is_instance_valid() {
                node = Some(idle);
                break;
            }
        }
        let mut node = match node {
            Some(node) => node,
            None => self.build_quad(look)?,
        };
        let shelf = &mut self.shelves[look as usize];
        shelf.busy += 1;
        shelf.peak = shelf.peak.max(shelf.busy);
        node.set_global_transform(at);
        node.set_transparency(0.0);
        let layer = if self.layer == 0 { 1 } else { self.layer };
        if node.get_layer_mask() != layer {
            node.set_layer_mask(layer);
        }
        node.set_visible(true);
        Some(node)
    }

    /// A new effect of `owner`, dropping its oldest at the cap.
    fn push(&mut self, cap: usize, row: Row) {
        let Self {
            rows,
            shelves,
            lamps,
            ..
        } = self;
        if rows.iter().filter(|r| r.owner == row.owner).count() >= cap
            && let Some(at) = rows.iter().position(|r| r.owner == row.owner)
        {
            let mut old = rows.remove(at);
            shelve(shelves, lamps, &mut old.body);
        }
        rows.push(row);
    }

    #[allow(clippy::too_many_arguments)]
    fn flash(
        &mut self,
        owner: i64,
        muzzle: Transform3D,
        size: f64,
        look: &[f64],
        rules: &Rules,
        mount: Option<&Mount>,
        pack: Option<Gd<Node3D>>,
    ) {
        let forward = v(-muzzle.basis.col_c()).normalized();
        let across = shot::core(size, randf());
        let turned = muzzle_free_turn(randf() * std::f64::consts::TAU);
        let at = Transform3D::new(
            turned * Basis::from_scale(Vector3::ONE * across as f32),
            muzzle.origin,
        );
        if let Some(node) = self.quad(Look::Flash, at) {
            let ride = mount.map(|m| Ride {
                scale: Some(across as f32),
                pack: pack.map(|p| (p, m.on)),
                ..Ride::at(m, at)
            });
            let fx = Effect {
                kind: Kind::Flash,
                life: FLASH_LIFE,
                size: across,
                ..Default::default()
            };
            let body = Body::Quad(Look::Flash, node);
            self.push(
                rules.live_cap,
                Row {
                    owner,
                    body,
                    fx,
                    ride,
                },
            );
        }
        let count = look[3].max(0.0) as usize;
        for index in 0..count {
            let petal = shot::petal(
                v(muzzle.origin),
                forward,
                size,
                look[4],
                look[7] > 0.0,
                (index, count),
                randf(),
            );
            let at = Transform3D::new(cols(petal.cols), g(petal.centre));
            let Some(node) = self.quad(Look::Petal, at) else {
                return;
            };
            let ride = mount.map(|m| Ride::at(m, at));
            let fx = Effect {
                kind: Kind::Beam,
                life: look[5],
                hold: look[6],
                ..Default::default()
            };
            let body = Body::Quad(Look::Petal, node);
            self.push(
                rules.live_cap,
                Row {
                    owner,
                    body,
                    fx,
                    ride,
                },
            );
        }
    }

    /// The flash's light, on the shooter's side of a wall and only where the camera may see it.
    #[allow(clippy::too_many_arguments)]
    fn light(
        &mut self,
        owner: i64,
        muzzle: Transform3D,
        size: f64,
        look: &[f64],
        rules: &Rules,
        eye: Option<Vec3>,
        space: Option<&mut Gd<PhysicsDirectSpaceState3D>>,
    ) {
        let lit = |r: &&Row| r.owner == owner && matches!(r.body, Body::Lamp(_));
        if rules.light_scale <= 0.0
            || rules.light_cap == 0
            || self.rows.iter().filter(lit).count() >= rules.light_cap
            || too_far(eye, v(muzzle.origin), rules.light_distance)
        {
            return;
        }
        let back_way = muzzle.basis.col_c().normalized_or_zero();
        let mut at = muzzle.origin + back_way * 0.05;
        if let Some(space) = space {
            let back = muzzle.origin + back_way * GUN_LENGTH;
            if let Some(wall) = wall_hit(space, back, at, rules.mask) {
                at = wall + (back - at).normalized_or_zero() * 0.1;
            }
            if eye.is_some_and(|e| wall_hit(space, g(e), at, rules.mask).is_some()) {
                return;
            }
        }
        if self.light_ok.is_valid() && !crate::gs_fx::lights::stock_light(&self.light_ok) {
            return;
        }
        let energy = 1.4 * size * look[0] / look[1].max(0.01) * rules.light_scale;
        let reach = (1.8 * size).min(look[2]);
        self.lamp(owner, at, energy, reach, FLASH_LIFE, rules.live_cap, None);
    }

    /// A flash light at `at`, on the layer in hand and lighting only that one.
    #[allow(clippy::too_many_arguments)]
    fn lamp(
        &mut self,
        owner: i64,
        at: Vector3,
        energy: f64,
        reach: f64,
        life: f64,
        cap: usize,
        ride: Option<Ride>,
    ) {
        let mut lamp = loop {
            match self.lamps.pop() {
                Some(lamp) if lamp.is_instance_valid() => break lamp,
                Some(_) => {}
                None => {
                    let Some(lamp) = self.build_lamp() else {
                        return;
                    };
                    break lamp;
                }
            }
        };
        // A camera skips a light whose own layer it cannot see.
        let (cull, layer) = match self.layer {
            0 => (u32::MAX, 1),
            own => (own, own),
        };
        if lamp.get_cull_mask() != cull || lamp.get_layer_mask() != layer {
            lamp.set_cull_mask(cull);
            lamp.set_layer_mask(layer);
        }
        lamp.set_global_position(at);
        lamp.set_param(Param::ENERGY, energy as f32);
        lamp.set_param(Param::RANGE, reach as f32);
        lamp.set_visible(true);
        let fx = Effect {
            kind: Kind::Flashlight,
            life,
            energy,
            ..Default::default()
        };
        let body = Body::Lamp(lamp);
        self.push(
            cap,
            Row {
                owner,
                body,
                fx,
                ride,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn tracer(
        &mut self,
        owner: i64,
        from: Vec3,
        to: Vec3,
        round: &[f64],
        cap: usize,
        mount: Option<&Mount>,
    ) {
        let total = f64::from(from.distance_to(to));
        let Some((life, length)) = shot::streak(total, round[1]) else {
            return;
        };
        // A speck at the muzzle until the frame draws it.
        let speck = Transform3D::new(Basis::from_scale(Vector3::ONE * 0.001), g(from));
        let Some(node) = self.quad(Look::Tracer, speck) else {
            return;
        };
        let fx = Effect {
            kind: Kind::Tracer,
            life,
            from,
            to,
            length,
            width: round[0],
            ..Default::default()
        };
        let body = Body::Quad(Look::Tracer, node);
        let ride = mount.map(|m| Ride {
            hold: Hold::Tail,
            ..Ride::at(m, Transform3D::IDENTITY)
        });
        self.push(
            cap,
            Row {
                owner,
                body,
                fx,
                ride,
            },
        );
    }

    /// The sound of a landed shot, when the numbers `r` carry how it is heard.
    #[cfg(feature = "audio")]
    fn hear(
        &mut self,
        owner: &Gd<Node3D>,
        found: &Found,
        body: bool,
        eye: Option<Vec3>,
        r: &[f64],
    ) {
        if r.len() < 13 {
            return;
        }
        let heard = Heard {
            volume_db: r[9],
            distance: r[10],
            cap: r[11].max(1.0) as usize,
            slow: r[12] != 0.0,
        };
        let mut owner = owner.clone();
        let hit = (found.collider.clone(), found.shape);
        let stream = self
            .impacts
            .as_mut()
            .and_then(|i| i.play(&mut owner, found.at, body, hit, eye.map(g), &heard));
        if let Some(stream) = stream
            && !owner.get_signal_connection_list("heard").is_empty()
        {
            // Unborrowed: who listens may ask this crowd something.
            let _free = self.base_mut();
            owner.emit_signal("heard", &[stream.to_variant()]);
        }
    }

    #[cfg(not(feature = "audio"))]
    fn hear(&mut self, _: &Gd<Node3D>, _: &Found, _: bool, _: Option<Vec3>, _: &[f64]) {}

    /// The impact's two quads and its mark. False when the shooter's cap or the distance drops them.
    fn impact(
        &mut self,
        owner: i64,
        found: &Found,
        body: bool,
        hit: f64,
        rules: &Rules,
        eye: Option<Vec3>,
    ) -> bool {
        let at = v(found.at);
        let live = self.rows.iter().filter(|r| r.owner == owner).count();
        if live > rules.live_cap - 2 || too_far(eye, at, rules.fx_distance) {
            return false;
        }
        let facing = if found.normal.is_finite() && !found.normal.is_zero_approx() {
            v(found.normal).normalized()
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let pieces = shot::impact(body, hit, (randf(), randf()));
        let looks = if body {
            [(Look::Hit, Kind::Hit), (Look::Mist, Kind::Mist)]
        } else {
            [(Look::Spark, Kind::Spark), (Look::Puff, Kind::Puff)]
        };
        for (piece, (look, kind)) in pieces.into_iter().zip(looks) {
            let centre = at + facing.scale(piece.lift);
            let scale = Basis::from_scale(Vector3::ONE * piece.size as f32);
            let Some(node) = self.quad(look, Transform3D::new(scale, g(centre))) else {
                continue;
            };
            let fx = Effect {
                kind,
                life: piece.life,
                size: piece.size,
                from: centre,
                to: facing.scale(0.4),
                ..Default::default()
            };
            let body = Body::Quad(look, node);
            self.push(
                rules.live_cap,
                Row {
                    owner,
                    body,
                    fx,
                    ride: None,
                },
            );
        }
        if !body && takes_marks(found.collider.as_ref()) {
            self.scar(owner, at, facing, hit, rules.mark_cap, eye);
        }
        true
    }

    fn scar(
        &mut self,
        owner: i64,
        at: Vec3,
        facing: Vec3,
        hit: f64,
        cap: usize,
        eye: Option<Vec3>,
    ) {
        while self.scars.iter().filter(|s| s.owner == owner).count() >= cap {
            let Some(old) = self.scars.iter().position(|s| s.owner == owner) else {
                break;
            };
            if let Some(old) = self.scars.remove(old) {
                put_back(&mut self.shelves, Look::Mark, &old.node);
            }
        }
        let size = shot::mark_size(hit, distance_scale(eye, at), randf());
        let axes = shot::mark_axes(facing, randf() * std::f64::consts::TAU, size);
        let place = Transform3D::new(cols(axes), g(at + facing.scale(0.004)));
        if let Some(node) = self.quad(Look::Mark, place) {
            let born = self.clock;
            self.scars.push_back(Scar { owner, node, born });
        }
    }

    /// Ages the marks: all together and oldest first, so the walk stops at the first one still holding.
    fn age_scars(&mut self, delta: f64, life: f64) {
        self.clock += delta;
        let mut done = 0;
        for scar in &mut self.scars {
            match mark(self.clock - scar.born, life) {
                Mark::Holding => break,
                Mark::Done => done += 1,
                Mark::Fading(transparency) => {
                    if scar.node.is_instance_valid() {
                        scar.node.set_transparency(transparency as f32);
                    }
                }
            }
        }
        for scar in self.scars.drain(..done) {
            put_back(&mut self.shelves, Look::Mark, &scar.node);
        }
    }

    /// Every `trim_secs` frees the idle quads the time since did not need. True while there may be some to free.
    fn trim(&mut self, delta: f64) -> bool {
        if self.trim_secs <= 0.0 {
            return false;
        }
        self.window += delta;
        let due = self.window >= self.trim_secs;
        let mut surplus = false;
        for shelf in &mut self.shelves {
            if due {
                let keep = shelf.peak.max(FLOOR).saturating_sub(shelf.busy);
                while shelf.idle.len() > keep {
                    if let Some(mut node) = shelf.idle.pop().filter(|n| n.is_instance_valid()) {
                        node.queue_free();
                    }
                }
                shelf.peak = shelf.busy;
            }
            surplus |= shelf.idle.len() + shelf.busy > FLOOR;
        }
        if due {
            self.window = 0.0;
        }
        surplus
    }
}

impl Row {
    fn alive(&self) -> bool {
        match &self.body {
            Body::Quad(_, n) => n.is_instance_valid(),
            Body::Lamp(l) => l.is_instance_valid(),
        }
    }

    /// Ages and draws the effect; false once it ended. A riding piece is only faded: [`Self::place`] moves it.
    fn step(&mut self, delta: f64, eye: Option<Vec3>) -> bool {
        let Self { body, fx, ride, .. } = self;
        let node = match body {
            Body::Lamp(lamp) => {
                return match fx.step(delta, eye, Vec3::default) {
                    Draw::Ended => false,
                    Draw::Energy(energy) => {
                        lamp.set_param(Param::ENERGY, energy as f32);
                        true
                    }
                    _ => true,
                };
            }
            Body::Quad(_, node) => node,
        };
        let draw = {
            let node = &*node;
            fx.step(delta, eye, || v(node.get_global_position()))
        };
        match draw {
            Draw::Ended => return false,
            Draw::Along(axes, centre) => {
                node.set_global_transform(Transform3D::new(cols(axes), g(centre)));
            }
            Draw::Fade(transparency) => node.set_transparency(transparency as f32),
            Draw::Look {
                at,
                scale,
                transparency,
                ..
            } => {
                if let Some(ride) = ride {
                    ride.scale = Some(scale);
                } else {
                    node.set_scale(Vector3::ONE * scale);
                }
                if let Some(at) = at {
                    node.set_global_position(g(at));
                }
                node.set_transparency(transparency as f32);
            }
            Draw::Script(_) | Draw::Still | Draw::Energy(_) => {}
        }
        true
    }

    /// Puts a riding piece where its seat is now; `pass` is the placing it is part of.
    fn place(&mut self, pass: u64, eye: Option<Vec3>) {
        let Some(ride) = self.ride.as_mut() else {
            return;
        };
        let Some(seat) = ride.seat.now(pass) else {
            return;
        };
        let node = match &mut self.body {
            Body::Quad(_, node) if node.is_instance_valid() => node,
            Body::Lamp(lamp) if lamp.is_instance_valid() => {
                if let Hold::At(local) = ride.hold {
                    lamp.set_global_position((seat * local).origin);
                }
                return;
            }
            _ => return,
        };
        match ride.hold {
            Hold::At(local) => {
                let mut now = seat * local;
                if let Some(scale) = ride.scale {
                    now.basis =
                        now.basis.orthonormalized() * Basis::from_scale(Vector3::ONE * scale);
                }
                node.set_global_transform(now);
            }
            Hold::Tail => {
                self.fx.from = v(seat.origin);
                if let Draw::Along(axes, centre) = self.fx.step(0.0, eye, Vec3::default) {
                    node.set_global_transform(Transform3D::new(cols(axes), g(centre)));
                }
            }
            Hold::Ribbon(to, width) => {
                if let Some(now) = ribbon(seat.origin, to, width) {
                    node.set_global_transform(now);
                }
            }
        }
        if let Some((pack, on)) = ride.pack.as_mut().filter(|(p, _)| p.is_instance_valid()) {
            let kept = pack.get_scale();
            pack.set_global_transform(seat * *on);
            pack.set_scale(kept);
        }
    }
}

impl Rules {
    /// From the numbers a shot is handed; `r` holds at least nine.
    fn read(r: &[f64]) -> Self {
        Self {
            live_cap: (r[0] as usize).max(2),
            mark_cap: (r[1] as usize).max(1),
            reach: r[2],
            light_scale: r[3],
            light_cap: r[4] as usize,
            light_distance: r[5],
            fx_distance: r[6],
            clear: r[7],
            mask: r[8] as u32,
        }
    }
}

/// A turn about the quad's own line of sight.
fn muzzle_free_turn(turn: f64) -> Basis {
    Basis::from_axis_angle(Vector3::FORWARD, turn as f32)
}

fn put_back(shelves: &mut [Shelf; LOOKS], look: Look, node: &Gd<MeshInstance3D>) {
    let shelf = &mut shelves[look as usize];
    shelf.busy = shelf.busy.saturating_sub(1);
    if node.is_instance_valid() {
        let mut node = node.clone();
        node.set_visible(false);
        shelf.idle.push(node);
    }
}

fn shelve(shelves: &mut [Shelf; LOOKS], lamps: &mut Vec<Gd<OmniLight3D>>, body: &mut Body) {
    match body {
        Body::Quad(look, node) => put_back(shelves, *look, node),
        Body::Lamp(lamp) => {
            if lamp.is_instance_valid() {
                lamp.set_visible(false);
                lamps.push(lamp.clone());
            }
        }
    }
}

fn too_far(eye: Option<Vec3>, at: Vec3, limit: f64) -> bool {
    limit > 0.0 && eye.is_some_and(|e| f64::from(e.distance_to(at)) > limit)
}

fn ray(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    to: Vector3,
    mask: u32,
    exclude: Option<&Array<Rid>>,
) -> Option<Found> {
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(from);
    query.set_to(to);
    query.set_collision_mask(mask);
    if let Some(exclude) = exclude {
        query.set_exclude(exclude);
    }
    let hit = space.intersect_ray(&query);
    Some(Found {
        at: hit.get("position")?.try_to().ok()?,
        normal: hit.get("normal")?.try_to().ok()?,
        collider: hit.get("collider").and_then(|c| c.try_to().ok()),
        shape: hit
            .get("shape")
            .and_then(|s| s.try_to_relaxed().ok())
            .unwrap_or(-1),
    })
}

/// Where a static wall stands between `from` and `to`.
fn wall_hit(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    to: Vector3,
    mask: u32,
) -> Option<Vector3> {
    if from.approx_eq(&to) {
        return None;
    }
    ray(space, from, to, mask, None)
        .filter(|f| is(f.collider.as_ref(), "StaticBody3D"))
        .map(|f| f.at)
}

/// Where the shot lands: the world by the ray, and the characters by `body_trace` when the game gave one.
fn trace(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    eye: Vector3,
    dir: Vector3,
    rules: &Rules,
    exclude: &Array<Rid>,
    body_trace: &Callable,
) -> Option<Found> {
    let to = eye + dir * rules.reach as f32;
    let mut found = ray(space, eye, to, rules.mask, Some(exclude));
    if !body_trace.is_valid() {
        return found;
    }
    let mut passed: Option<Array<Rid>> = None;
    for pass in 1..=PASSES {
        let Some(body) = found
            .as_ref()
            .and_then(|f| f.collider.clone())
            .and_then(|c| c.try_cast::<godot::classes::CharacterBody3D>().ok())
        else {
            break;
        };
        if pass == PASSES {
            found = None;
            break;
        }
        let passed = passed.get_or_insert_with(|| exclude.duplicate_shallow());
        passed.push(body.get_rid());
        found = ray(space, eye, to, rules.mask, Some(passed));
    }
    let reach = found
        .as_ref()
        .map_or(rules.reach, |f| f64::from(eye.distance_to(f.at)));
    told(body_trace, eye, dir, reach).or(found)
}

/// What the script's own trace answers: a dictionary of position, normal, collider and shape, or empty for a miss.
fn told(tracer: &Callable, eye: Vector3, dir: Vector3, reach: f64) -> Option<Found> {
    let said = tracer.call(&[eye.to_variant(), dir.to_variant(), reach.to_variant()]);
    let d = said.try_to::<VarDictionary>().ok()?;
    Some(Found {
        at: d.get("position")?.try_to().ok()?,
        normal: d
            .get("normal")
            .and_then(|n| n.try_to().ok())
            .unwrap_or(-dir),
        collider: d.get("collider").and_then(|c| c.try_to().ok()),
        shape: d
            .get("shape")
            .and_then(|s| s.try_to_relaxed().ok())
            .unwrap_or(-1),
    })
}

fn is(collider: Option<&Gd<Node>>, class: &str) -> bool {
    collider.is_some_and(|c| c.is_class(class))
}

/// Whether a hit on `collider` bleeds: a character, a ragdoll's bone or a node of the group `aw_body`, and never one of
/// `aw_not_body`.
fn is_body(collider: Option<&Gd<Node>>) -> bool {
    collider.is_some_and(|c| {
        !c.is_in_group("aw_not_body")
            && (c.is_class("CharacterBody3D")
                || c.is_class("PhysicalBone3D")
                || c.is_in_group("aw_body"))
    })
}

/// Whether a mark may stay on `collider`: only on what does not move.
fn takes_marks(collider: Option<&Gd<Node>>) -> bool {
    (is(collider, "StaticBody3D") && !is(collider, "AnimatableBody3D"))
        || is(collider, "CSGShape3D")
        || is(collider, "GridMap")
}

/// Whether a hit on `collider` shows at all: not on the sky, nor on a node of the group `aw_no_impact`.
fn draws(collider: Option<&Gd<Node>>) -> bool {
    collider.is_none_or(|c| {
        !c.is_in_group("aw_no_impact")
            && !(c.has_meta("hull_kind") && c.get_meta("hull_kind").to_string() == "sky")
    })
}
