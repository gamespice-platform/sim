//! `GSSimFxBloodPool`: the blood of a `GSFxDecals`. It owns the splatters on show and the ones waiting, casts the rays a
//! shot paints with, places the marks and fades them. The script supplies the art, the settings and new nodes.

use std::collections::VecDeque;

use godot::classes::base_material_3d::TextureParam;
use godot::classes::decal::DecalTexture;
use godot::classes::{
    BaseMaterial3D, Decal, MeshInstance3D, PhysicsRayQueryParameters3D, QuadMesh,
    RandomNumberGenerator, Texture2D, World3D,
};
use godot::prelude::*;

use crate::game_frame::obj;
use crate::names::{names, read};
use crate::stock::Stock;
use godot::classes::Time;

names!(Keys {
    gore,
    blood_size_min,
    blood_size_max,
    blood_hold,
    blood_fade,
    depth
});

/// How far a quad stands off its surface, so it does not fight it for depth.
const LIFT: f32 = 0.012;
/// The golden angle, in radians: successive rays of a burst never line up.
const TWIST: f64 = 2.399963;

struct Splat {
    node: Gd<Node3D>,
    age: f64,
}

/// What a mark lies on, and which way.
struct Pose {
    at: Vector3,
    right: Vector3,
    up: Vector3,
    normal: Vector3,
}

fn pose(at: Vector3, normal: Vector3, roll: f64) -> Pose {
    let n = if normal.length_squared() > 0.0001 {
        normal.normalized()
    } else {
        Vector3::UP
    };
    let toward = if n.y.abs() < 0.99 {
        Vector3::UP
    } else {
        Vector3::FORWARD
    };
    let up = (toward - n * toward.dot(n))
        .normalized()
        .rotated(n, roll.to_radians() as f32);
    Pose {
        at,
        right: up.cross(n),
        up,
        normal: n,
    }
}

/// The colour a mark is drawn with: a decal's modulate, or the albedo of a quad's own material.
fn alpha_of(node: &Gd<Node3D>) -> f32 {
    if let Ok(decal) = node.clone().try_cast::<Decal>() {
        return decal.get_modulate().a;
    }
    quad_material(node).map_or(0.0, |m| m.get_albedo().a)
}

fn quad_material(node: &Gd<Node3D>) -> Option<Gd<BaseMaterial3D>> {
    let quad = node.clone().try_cast::<MeshInstance3D>().ok()?;
    quad.get_material_override()?.try_cast().ok()
}

fn fade(node: &Gd<Node3D>, alpha: f32) {
    if let Ok(mut decal) = node.clone().try_cast::<Decal>() {
        let mut colour = decal.get_modulate();
        colour.a = alpha;
        decal.set_modulate(colour);
    } else if let Some(mut material) = quad_material(node) {
        let mut colour = material.get_albedo();
        colour.a = alpha;
        material.set_albedo(colour);
    }
}

/// Puts a mark of `width` metres at `pose`.
fn lay(
    node: &mut Gd<Node3D>,
    art: &Gd<Texture2D>,
    pose: &Pose,
    width: f32,
    depth: f32,
    tint: Color,
) {
    if let Ok(mut decal) = node.clone().try_cast::<Decal>() {
        // A Decal projects along its -Y, so Y is the surface normal; the texture's top is -Z.
        decal.set_basis(Basis::from_cols(pose.right, pose.normal, -pose.up));
        decal.set_position(pose.at);
        decal.set_size(Vector3::new(width, depth, width));
        decal.set_texture(DecalTexture::ALBEDO, art);
        decal.set_modulate(tint);
    } else {
        node.set_basis(Basis::from_cols(pose.right, pose.up, pose.normal));
        node.set_position(pose.at + pose.normal * LIFT);
        let mesh = node
            .clone()
            .try_cast::<MeshInstance3D>()
            .ok()
            .and_then(|m| m.get_mesh())
            .and_then(|m| m.try_cast::<QuadMesh>().ok());
        if let Some(mut mesh) = mesh {
            mesh.set_size(Vector2::new(width, width));
        }
        if let Some(mut material) = quad_material(node) {
            material.set_texture(TextureParam::ALBEDO, art);
            material.set_albedo(tint);
        }
    }
    node.set_visible(true);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxBloodPool {
    k: Keys,
    root: Option<Gd<Node3D>>,
    rng: Option<Gd<RandomNumberGenerator>>,
    #[init(val = Callable::invalid())]
    make: Callable,
    #[init(val = Callable::invalid())]
    art: Callable,
    config: Option<Gd<Resource>>,
    #[init(val = Color::WHITE)]
    tint: Color,
    /// The pictures, asked for with the first mark after a settings change; `None` until then.
    frames: Option<Vec<Gd<Texture2D>>>,
    /// How many marks may lie about, 0 for none.
    cap: i64,
    live: VecDeque<Splat>,
    idle: Vec<Gd<Node3D>>,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimFxBloodPool {
    /// `make` returns a new mark, not yet in the tree; it goes under `root`; `art` returns the pictures.
    #[func]
    fn setup(
        &mut self,
        root: Gd<Node3D>,
        rng: Gd<RandomNumberGenerator>,
        make: Callable,
        art: Callable,
    ) {
        crate::calls::hit("GSSimFxBloodPool.setup");
        self.root = Some(root);
        self.rng = Some(rng);
        self.make = make;
        self.art = art;
    }

    /// The `GSFxDecalConfig` in force, read again on every use, its colour as one and the cap it gives (0 draws none).
    #[func]
    fn configure(&mut self, config: Gd<Resource>, tint: Color, cap: i64) {
        crate::calls::hit("GSSimFxBloodPool.configure");
        self.config = Some(config);
        self.tint = tint;
        self.frames = None;
        self.cap = cap.max(0);
        self.shrink(self.cap);
    }

    /// One mark, the oldest one moved when the cap is reached. `frame` below 0 is a random picture.
    #[func]
    pub(crate) fn splatter(
        &mut self,
        at: Vector3,
        normal: Vector3,
        scale: f64,
        frame: i64,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimFxBloodPool.splatter");
        self.mark(at, normal, scale, frame)
    }

    /// The mark of one ray, or null when it meets nothing within `reach`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn splat_ray(
        &mut self,
        world: Gd<World3D>,
        origin: Vector3,
        direction: Vector3,
        reach: f64,
        mask: u32,
        scale: f64,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimFxBloodPool.splat_ray");
        if self.cap <= 0 {
            return None;
        }
        let (at, normal) = self.cast(&world, origin, direction, reach, mask)?;
        self.mark(at, normal, scale, -1)
    }

    /// The marks of `count` rays fanned `spread` radians about `direction`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn splat_burst(
        &mut self,
        world: Gd<World3D>,
        origin: Vector3,
        direction: Vector3,
        count: i64,
        spread: f64,
        reach: f64,
        mask: u32,
        scale: f64,
    ) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimFxBloodPool.splat_burst");
        let mut drawn = Array::new();
        if self.cap <= 0 || direction.length() < 0.001 {
            return drawn;
        }
        let axis = direction.normalized();
        let toward = if axis.y.abs() < 0.95 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let side = axis.cross(toward).normalized();
        let up = axis.cross(side);
        for i in 0..count {
            // An even fan with a golden-angle twist, so a small count still covers the cone without a pattern.
            let ring = i as f64 / (count - 1).max(1) as f64;
            let (across, along) = (i as f64 * TWIST).sin_cos();
            let (out, ahead) = (spread * ring.sqrt()).sin_cos();
            let ray = axis * ahead as f32 + (side * along as f32 + up * across as f32) * out as f32;
            let Some((at, normal)) = self.cast(&world, origin, ray, reach, mask) else {
                continue;
            };
            if let Some(node) = self.mark(at, normal, scale, -1) {
                drawn.push(&node);
            }
        }
        drawn
    }

    /// Ages every mark, fades those past the hold and keeps the finished ones for reuse. A hold of 0 never fades.
    #[func]
    pub(crate) fn advance(&mut self, delta: f64) {
        crate::calls::hit("GSSimFxBloodPool.advance");
        let Some(config) = &self.config else { return };
        let hold: f64 = read(config, &self.k.blood_hold);
        if hold <= 0.0 || self.live.is_empty() {
            return;
        }
        let fading: f64 = read(config, &self.k.blood_fade);
        let idle = &mut self.idle;
        self.live.retain_mut(|splat| {
            if !splat.node.is_instance_valid() {
                return false;
            }
            splat.age += delta;
            let over = splat.age - hold;
            if over >= fading {
                splat.node.set_visible(false);
                idle.push(splat.node.clone());
                return false;
            }
            if over > 0.0 {
                fade(&splat.node, (1.0 - over / fading.max(0.001)) as f32);
            }
            true
        });
    }

    /// Takes every mark off; the nodes wait for reuse.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimFxBloodPool.clear");
        self.shrink(0);
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimFxBloodPool.count");
        self.live.len() as i64
    }

    /// Every mark made, on show or waiting.
    #[func]
    fn pool_size(&self) -> i64 {
        crate::calls::hit("GSSimFxBloodPool.pool_size");
        (self.live.len() + self.idle.len()) as i64
    }

    /// The opacity of the `n`th oldest mark on show.
    #[func]
    fn alpha(&self, n: i64) -> f64 {
        crate::calls::hit("GSSimFxBloodPool.alpha");
        let splat = usize::try_from(n).ok().and_then(|n| self.live.get(n));
        splat
            .filter(|s| s.node.is_instance_valid())
            .map_or(0.0, |s| f64::from(alpha_of(&s.node)))
    }
}

impl GSSimFxBloodPool {
    fn shrink(&mut self, cap: i64) {
        while self.live.len() as i64 > cap {
            let Some(mut splat) = self.live.pop_front() else {
                break;
            };
            if splat.node.is_instance_valid() {
                splat.node.set_visible(false);
                self.idle.push(splat.node);
            }
        }
    }

    /// The `pick`th picture, or null when the art is missing.
    fn picture(&mut self, pick: usize) -> Option<Gd<Texture2D>> {
        let art = &self.art;
        let frames = self.frames.get_or_insert_with(|| {
            let given = art.callv(&varray![]).try_to::<Array<Gd<Texture2D>>>();
            given.map(|a| a.iter_shared().collect()).unwrap_or_default()
        });
        frames.get(pick % frames.len().max(1)).cloned()
    }

    fn mark(&mut self, at: Vector3, normal: Vector3, scale: f64, frame: i64) -> Option<Gd<Node3D>> {
        let cap = self.cap;
        if cap <= 0 {
            return None;
        }
        let config = self.config.clone()?;
        // Read on every mark: a game may flip `gore` on the config without applying it again.
        if !read::<bool>(&config, &self.k.gore) {
            return None;
        }
        let mut rng = self.rng.clone()?;
        let pick = if frame >= 0 {
            frame as usize
        } else {
            rng.randi() as usize
        };
        let art = self.picture(pick)?;
        let mut node = self.take(cap)?;
        let low: f32 = read(&config, &self.k.blood_size_min);
        let high: f32 = read(&config, &self.k.blood_size_max);
        let width = (f64::from(rng.randf_range(low, high)) * scale) as f32;
        let roll = f64::from(rng.randf()) * 360.0;
        let depth: f32 = read(&config, &self.k.depth);
        lay(
            &mut node,
            &art,
            &pose(at, normal, roll),
            width,
            depth,
            self.tint,
        );
        self.live.push_back(Splat {
            node: node.clone(),
            age: 0.0,
        });
        Some(node)
    }

    /// The oldest mark when the cap is reached, else a waiting one, else a new one.
    fn take(&mut self, cap: i64) -> Option<Gd<Node3D>> {
        while self.live.len() as i64 >= cap {
            let splat = self.live.pop_front()?;
            if splat.node.is_instance_valid() {
                return Some(splat.node);
            }
        }
        while let Some(node) = self.idle.pop() {
            if node.is_instance_valid() {
                return Some(node);
            }
        }
        let mut root = self.root.clone().filter(|r| r.is_instance_valid())?;
        let node = self.make.callv(&varray![]).try_to::<Gd<Node3D>>().ok()?;
        root.add_child(&node);
        Some(node)
    }

    fn cast(
        &mut self,
        world: &Gd<World3D>,
        origin: Vector3,
        direction: Vector3,
        reach: f64,
        mask: u32,
    ) -> Option<(Vector3, Vector3)> {
        if direction.length() < 0.001 {
            return None;
        }
        let mut space = world.clone().get_direct_space_state()?;
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_from(origin);
        ray.set_to(origin + direction.normalized() * reach as f32);
        ray.set_collision_mask(mask);
        let hit = space.intersect_ray(&*ray);
        let at = hit.get("position")?.try_to::<Vector3>().ok()?;
        let normal = hit.get("normal")?.try_to::<Vector3>().ok()?;
        Some((at, normal))
    }
}

static DECALS: Stock = Stock::new(
    "gs_fx_decals.gd",
    &["splatter_ray", "splatter", "splatter_burst"],
);
static BLOOD: Stock = Stock::new("gs_fx_blood.gd", &["splat_ray"]);

/// The world a blood node paints in and the layers its rays meet.
fn canvas(blood: &Gd<Object>) -> Option<(Gd<World3D>, u32)> {
    let world = blood
        .clone()
        .try_cast::<Node>()
        .ok()?
        .get_viewport()?
        .find_world_3d()?;
    Some((world, blood.get("mask").to::<i64>() as u32))
}

/// One ray of a `GSFxBlood`: the mark where it lands, or none.
pub(crate) fn ray(
    blood: &Gd<Object>,
    origin: Vector3,
    direction: Vector3,
    reach: f64,
    scale: f64,
) -> Option<Gd<Node3D>> {
    if direction.length() < 0.001 {
        return None;
    }
    let (world, mask) = canvas(blood)?;
    let mut decals = obj(blood, "decals")?;
    if !DECALS.extends(&decals) || DECALS.own(&decals) & 1 != 0 {
        return decals
            .call(
                "splatter_ray",
                vslice![world, origin, direction, reach, i64::from(mask), scale],
            )
            .try_to()
            .ok();
    }
    let mut pool = decals.get("_pool").try_to::<Gd<GSSimFxBloodPool>>().ok()?;
    pool.bind_mut()
        .splat_ray(world, origin, direction, reach, mask, scale)
}

/// [`ray`], through a game's own `splat_ray` when it has one.
fn hooked(
    blood: &Gd<Object>,
    origin: Vector3,
    direction: Vector3,
    reach: f64,
    scale: f64,
) -> Option<Gd<Node3D>> {
    if BLOOD.own(blood) != 0 {
        return blood
            .clone()
            .call("splat_ray", vslice![origin, direction, reach, scale])
            .try_to()
            .ok();
    }
    ray(blood, origin, direction, reach, scale)
}

/// Blood on the first surface behind `to`, seen from `from`.
pub(crate) fn behind(
    blood: &Gd<Object>,
    from: Vector3,
    to: Vector3,
    reach: f64,
    scale: f64,
) -> Option<Gd<Node3D>> {
    let along = to - from;
    if along.length() < 0.01 {
        return None;
    }
    hooked(blood, to, along.normalized(), reach, scale)
}

/// Blood on the floor under `feet`; the ray starts `lift` above them.
pub(crate) fn below(
    blood: &Gd<Object>,
    feet: Vector3,
    reach: f64,
    lift: f64,
    scale: f64,
) -> Option<Gd<Node3D>> {
    let origin = feet + Vector3::new(0.0, lift as f32, 0.0);
    hooked(blood, origin, Vector3::DOWN, reach, scale)
}

/// A fan of `count` rays from `origin`: the marks drawn.
#[allow(clippy::too_many_arguments)] // what a spray is
pub(crate) fn spray(
    blood: &Gd<Object>,
    origin: Vector3,
    direction: Vector3,
    count: i64,
    spread: f64,
    reach: f64,
    scale: f64,
) -> Array<Gd<Node3D>> {
    let Some((world, mask)) = canvas(blood) else {
        return Array::new();
    };
    let Some(mut decals) = obj(blood, "decals") else {
        return Array::new();
    };
    if !DECALS.extends(&decals) || DECALS.own(&decals) & 4 != 0 {
        let args = vslice![
            world,
            origin,
            direction,
            count,
            spread,
            reach,
            i64::from(mask),
            scale
        ];
        return decals
            .call("splatter_burst", args)
            .try_to()
            .unwrap_or_default();
    }
    let Ok(mut pool) = decals.get("_pool").try_to::<Gd<GSSimFxBloodPool>>() else {
        return Array::new();
    };
    pool.bind_mut()
        .splat_burst(world, origin, direction, count, spread, reach, mask, scale)
}

/// A confirmed body hit paints the first surface behind the point.
pub(crate) fn body(
    blood: &Gd<Object>,
    victim: i64,
    point: Vector3,
    from: Vector3,
    reach: f64,
    scale: f64,
) -> Option<Gd<Node3D>> {
    if !matches!(victim / 1_000_000_000_000, 1 | 2) {
        return None;
    }
    let direction = point - from;
    if direction.length() < 0.01 {
        return None;
    }
    ray(blood, point, direction.normalized_or_zero(), reach, scale)
}

/// A remote splat has the server's surface, a local distance limit and a per-second cap.
pub(crate) fn splat_at(
    blood: &mut Gd<Object>,
    point: Vector3,
    normal: Vector3,
    within: f64,
) -> Option<Gd<Node3D>> {
    let camera = blood
        .clone()
        .try_cast::<Node>()
        .ok()?
        .get_viewport()?
        .get_camera_3d()?;
    if f64::from(camera.get_global_position().distance_to(point)) > within {
        return None;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    let mut count = blood.get("_window_count").to::<i64>();
    if now - blood.get("_window_start").to::<i64>() >= 1000 {
        blood.set("_window_start", &now.to_variant());
        count = 0;
    }
    if count >= 20 {
        return None;
    }
    blood.set("_window_count", &(count + 1).to_variant());
    let mut decals = obj(blood, "decals")?;
    if !DECALS.extends(&decals) || DECALS.own(&decals) & 2 != 0 {
        return decals
            .call("splatter", &vslice![point, normal])
            .try_to()
            .ok();
    }
    let mut pool = decals.get("_pool").try_to::<Gd<GSSimFxBloodPool>>().ok()?;
    pool.bind_mut().splatter(point, normal, 1.0, -1)
}

#[godot_api(secondary)]
impl GSSimFxBloodPool {
    #[func]
    fn remote_splat(
        mut blood: Gd<Object>,
        point: Vector3,
        normal: Vector3,
        within: f64,
    ) -> Option<Gd<Node3D>> {
        splat_at(&mut blood, point, normal, within)
    }

    /// `GSFxBlood.splat_behind`.
    #[func]
    fn behind(
        blood: Gd<Object>,
        from: Vector3,
        to: Vector3,
        reach: f64,
        scale: f64,
    ) -> Option<Gd<Node3D>> {
        behind(&blood, from, to, reach, scale)
    }

    /// `GSFxBlood.splat_below`.
    #[func]
    fn below(
        blood: Gd<Object>,
        feet: Vector3,
        reach: f64,
        lift: f64,
        scale: f64,
    ) -> Option<Gd<Node3D>> {
        below(&blood, feet, reach, lift, scale)
    }

    /// `GSFxBlood.splat_ray`.
    #[func]
    fn along(
        blood: Gd<Object>,
        origin: Vector3,
        direction: Vector3,
        reach: f64,
        scale: f64,
    ) -> Option<Gd<Node3D>> {
        ray(&blood, origin, direction, reach, scale)
    }

    /// `GSFxBlood.splat_burst`.
    #[func]
    #[allow(clippy::too_many_arguments)] // what a spray is
    fn spray(
        blood: Gd<Object>,
        origin: Vector3,
        direction: Vector3,
        count: i64,
        spread: f64,
        reach: f64,
        scale: f64,
    ) -> Array<Gd<Node3D>> {
        spray(&blood, origin, direction, count, spread, reach, scale)
    }

    #[func]
    fn body_splat(
        blood: Gd<Object>,
        victim: i64,
        point: Vector3,
        from: Vector3,
        reach: f64,
        scale: f64,
    ) -> Option<Gd<Node3D>> {
        body(&blood, victim, point, from, reach, scale)
    }
}
