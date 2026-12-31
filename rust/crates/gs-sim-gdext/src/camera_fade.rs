//! `GSSimCameraFade`: a frame of GameSpice Core's `GSCameraFade`, whole: who stands at the camera or on the line to its
//! focus (physics bodies and `bodies_fn`'s characters), whose meshes that is, and the fade itself. Drawing only.
//!
//! `bodies_fn`, `root_fn` and a subclass's own `_analytic` run with nothing here borrowed, so they may use the fade.

use godot::classes::{
    Camera3D, CapsuleShape3D, GeometryInstance3D, PhysicsDirectSpaceState3D,
    PhysicsShapeQueryParameters3D, Shape3D, SphereShape3D, World3D,
};
use godot::prelude::*;

use crate::camera_crowd::Crowd;
use crate::names::{names, read};

/// Bodies one query reports.
const MOST: i32 = 16;

names!(Keys {
    collision_mask,
    near,
    line_radius,
    focus_clearance,
    faded,
    fade_time,
    body_radius,
    body_height,
    bodies_fn,
    root_fn,
    excluded = "_excluded",
    analytic = "_analytic",
});

struct Mesh {
    node: Gd<GeometryInstance3D>,
    /// This fade hid it, so this fade shows it again.
    hidden: bool,
}

struct Entry {
    root: Gd<Node>,
    collider: InstanceId,
    meshes: Vec<Mesh>,
    amount: f64,
    target: f64,
}

impl Entry {
    fn apply(&mut self, amount: f64) {
        self.amount = amount;
        for mesh in &mut self.meshes {
            if !mesh.node.is_instance_valid() {
                continue;
            }
            mesh.node.set_transparency(amount as f32);
            // Fully faded is also not drawn: an unshaded figure at transparency 1 is still a grey slab.
            if amount >= 0.99 && mesh.node.is_visible() {
                mesh.node.set_visible(false);
                mesh.hidden = true;
            } else if amount < 0.99 && mesh.hidden {
                mesh.node.set_visible(true);
                mesh.hidden = false;
            }
        }
    }

    /// Adds the meshes under the root not known yet, at the amount the rest are at: a figure may rebuild its avatar
    /// while faded. A camera's subtree is somebody's view model and is left alone.
    fn collect(&mut self) {
        let mut stack = vec![self.root.clone()];
        while let Some(node) = stack.pop() {
            if node.clone().try_cast::<Camera3D>().is_ok() {
                continue;
            }
            stack.extend(node.get_children().iter_shared());
            let Ok(mut mesh) = node.try_cast::<GeometryInstance3D>() else {
                continue;
            };
            let id = mesh.instance_id();
            if !self
                .meshes
                .iter()
                .any(|m| m.node.instance_id_unchecked() == id)
            {
                mesh.set_transparency(self.amount as f32);
                self.meshes.push(Mesh {
                    node: mesh,
                    hidden: false,
                });
            }
        }
    }
}

struct Query {
    params: Gd<PhysicsShapeQueryParameters3D>,
    ball: Gd<SphereShape3D>,
    line: Gd<CapsuleShape3D>,
    collider: Variant,
}

impl Query {
    fn new() -> Self {
        let mut params = PhysicsShapeQueryParameters3D::new_gd();
        params.set_collide_with_areas(false);
        Self {
            params,
            ball: SphereShape3D::new_gd(),
            line: CapsuleShape3D::new_gd(),
            collider: "collider".to_variant(),
        }
    }

    fn colliders(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        shape: &Gd<Shape3D>,
        at: Transform3D,
        amount: f64,
        wanted: &mut Vec<Wanted>,
    ) {
        self.params.set_shape(shape);
        self.params.set_transform(at);
        let hits = space
            .intersect_shape_ex(&self.params)
            .max_results(MOST)
            .done();
        for hit in hits.iter_shared() {
            let body = hit
                .get(&self.collider)
                .and_then(|c| c.try_to::<Gd<Object>>().ok());
            if let Some(body) = body {
                want(wanted, body, amount, false);
            }
        }
    }
}

/// A body to fade, and how far.
type Wanted = (Gd<Object>, f64);

/// One amount per body: the first stays, or with `over` the last.
fn want(wanted: &mut Vec<Wanted>, body: Gd<Object>, amount: f64, over: bool) {
    let id = body.instance_id();
    match wanted
        .iter_mut()
        .find(|w| w.0.instance_id_unchecked() == id)
    {
        Some(w) if over => w.1 = amount,
        Some(_) => {}
        None => wanted.push((body, amount)),
    }
}

/// The line's direction and its length short of the focus's clearance; no length when it is too short to test.
fn line(from: Vector3, to: Vector3, clearance: f64, radius: f64) -> (Vector3, Option<f64>) {
    let offset = to - from;
    let length = f64::from(offset.length()) - clearance;
    (
        offset.normalized_or_zero(),
        (length > radius * 2.0).then_some(length),
    )
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCameraFade {
    keys: Keys,
    query: Option<Query>,
    fading: Vec<Entry>,
}

#[godot_api]
impl GSSimCameraFade {
    /// One frame of [param fade] (a `GSCameraFade`: its sizes, mask, exclusions and callables). How many bodies are
    /// faded or fading. [param hooked]: its script has its own `_analytic`, which is called with the table of bodies.
    #[func(gd_self)]
    fn update(
        mut this: Gd<Self>,
        fade: Gd<Node>,
        world: Option<Gd<World3D>>,
        camera: Vector3,
        focus: Vector3,
        delta: f64,
        hooked: bool,
    ) -> i64 {
        crate::calls::hit("GSSimCameraFade.update");
        let mut wanted = this.bind_mut().bodies(&fade, world, camera, focus);
        let (bodies_fn, root_fn) = {
            let me = this.bind();
            (
                read_callable(&fade, &me.keys.bodies_fn),
                read_callable(&fade, &me.keys.root_fn),
            )
        };
        if let Some(bodies_fn) = bodies_fn {
            if hooked {
                ask_script(&this, &fade, camera, focus, &mut wanted);
            } else {
                let crowd = this.bind().crowd(&fade, camera, focus);
                let on_line = read(&fade, &this.bind().keys.faded);
                crowd.hits(&crowd_of(&bodies_fn), |_, body, close| {
                    let amount = if close { 1.0 } else { on_line };
                    want(&mut wanted, body.upcast(), amount, true);
                });
            }
        }
        if wanted.is_empty() && this.bind().fading.is_empty() {
            return 0;
        }
        let mut roots = Vec::with_capacity(wanted.len());
        for (body, amount) in wanted {
            let root = match &root_fn {
                Some(f) => f
                    .callv(&varray![&body.to_variant()])
                    .try_to::<Gd<Node>>()
                    .ok(),
                None => body.clone().try_cast::<Node>().ok(),
            };
            roots.push((root, body.instance_id_unchecked(), amount));
        }
        this.bind_mut().step(&fade, roots, delta)
    }

    /// The node's own frame: [method update] from the camera it hangs off to its focus, or from the camera to itself.
    #[func(gd_self)]
    pub(crate) fn frame(this: Gd<Self>, fade: Gd<Node>, delta: f64, hooked: bool) {
        crate::calls::hit("GSSimCameraFade.frame");
        let Some(camera) = fade.get_parent().and_then(|p| p.try_cast::<Node3D>().ok()) else {
            return;
        };
        if !camera.is_inside_tree() {
            return;
        }
        let at = camera.get_global_position();
        let focus = fade.get("focus").try_to::<Option<Gd<Node3D>>>();
        let focus = focus.ok().flatten().filter(|f| f.is_inside_tree());
        let to = focus.map_or(at, |f| f.get_global_position());
        Self::update(this, fade, camera.get_world_3d(), at, to, delta, hooked);
    }

    /// The stock test of `bodies_fn`'s characters alone, into [param wanted] (body to amount): what a subclass's
    /// `_analytic` gets from its `super()`.
    #[func]
    fn analytic(&self, fade: Gd<Node>, camera: Vector3, focus: Vector3, mut wanted: VarDictionary) {
        crate::calls::hit("GSSimCameraFade.analytic");
        let Some(bodies_fn) = read_callable(&fade, &self.keys.bodies_fn) else {
            return;
        };
        let on_line: f64 = read(&fade, &self.keys.faded);
        self.crowd(&fade, camera, focus)
            .hits(&crowd_of(&bodies_fn), |_, body, close| {
                wanted.set(&body, if close { 1.0 } else { on_line });
            });
    }

    /// Puts every faded body back as it was.
    #[func]
    fn release(&mut self) {
        crate::calls::hit("GSSimCameraFade.release");
        for mut entry in std::mem::take(&mut self.fading) {
            entry.apply(0.0);
        }
    }

    /// How many bodies are faded or fading.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimCameraFade.count");
        self.fading.len() as i64
    }

    /// How far [param root] is faded; 0 when it is not.
    #[func]
    fn amount(&self, root: Gd<Node>) -> f64 {
        crate::calls::hit("GSSimCameraFade.amount");
        let id = root.instance_id();
        let entry = self.fading.iter().find(|e| e.is(id));
        entry.map_or(0.0, |e| e.amount)
    }
}

impl Entry {
    fn is(&self, root: InstanceId) -> bool {
        self.root.instance_id_unchecked() == root
    }
}

/// A callable property that is set, or `None`.
fn read_callable(of: &Gd<Node>, name: &StringName) -> Option<Callable> {
    let call = of.get(name).try_to::<Callable>().ok()?;
    call.is_valid().then_some(call)
}

/// What `bodies_fn` answers, whatever its array is typed as.
fn crowd_of(bodies_fn: &Callable) -> VarArray {
    let got = bodies_fn.callv(&varray![]);
    if let Ok(plain) = got.try_to::<VarArray>() {
        return plain;
    }
    got.try_to::<AnyArray>()
        .map(|typed| typed.iter_shared().collect())
        .unwrap_or_default()
}

/// The subclass's own `_analytic`, given the bodies so far and free to change them.
fn ask_script(
    this: &Gd<GSSimCameraFade>,
    fade: &Gd<Node>,
    camera: Vector3,
    focus: Vector3,
    wanted: &mut Vec<Wanted>,
) {
    let mut table = VarDictionary::new();
    for (body, amount) in wanted.iter() {
        table.set(body, *amount);
    }
    let name = this.bind().keys.analytic.clone();
    let args = [camera.to_variant(), focus.to_variant(), table.to_variant()];
    fade.clone().call(&name, &args);
    wanted.clear();
    for (body, amount) in table.iter_shared() {
        if let Ok(body) = body.try_to::<Gd<Object>>() {
            want(wanted, body, amount.try_to_relaxed().unwrap_or(0.0), true);
        }
    }
}

impl GSSimCameraFade {
    fn crowd(&self, fade: &Gd<Node>, camera: Vector3, focus: Vector3) -> Crowd {
        let k = &self.keys;
        let radius: f64 = read(fade, &k.line_radius);
        let (way, length) = line(camera, focus, read(fade, &k.focus_clearance), radius);
        Crowd {
            camera,
            line_end: camera + way * length.unwrap_or(0.0) as f32,
            near: read(fade, &k.near),
            line: if length.is_some() { radius } else { -1.0 },
            radius: read(fade, &k.body_radius),
            height: read(fade, &k.body_height),
        }
    }

    /// The physics bodies at the camera or on the line.
    fn bodies(
        &mut self,
        fade: &Gd<Node>,
        world: Option<Gd<World3D>>,
        camera: Vector3,
        focus: Vector3,
    ) -> Vec<Wanted> {
        let mut wanted = Vec::new();
        let k = &self.keys;
        let mask: i64 = read(fade, &k.collision_mask);
        if mask == 0 {
            return wanted;
        }
        let Some(mut space) = world.and_then(|w| w.get_direct_space_state()) else {
            return wanted;
        };
        let query = self.query.get_or_insert_with(Query::new);
        query.params.set_collision_mask(mask as u32);
        query
            .params
            .set_exclude(&read::<Array<Rid>>(fade, &k.excluded));
        let near: f64 = read(fade, &k.near);
        if near > 0.0 {
            query.ball.set_radius(near as f32);
            let ball = query.ball.clone().upcast();
            let at = Transform3D::new(Basis::IDENTITY, camera);
            query.colliders(&mut space, &ball, at, 1.0, &mut wanted);
        }
        let radius: f64 = read(fade, &k.line_radius);
        let (way, length) = line(camera, focus, read(fade, &k.focus_clearance), radius);
        if let Some(length) = length {
            query.line.set_radius(radius as f32);
            query.line.set_height(length as f32);
            // A capsule stands along its own Y: turn that onto the line.
            let mut x = way.cross(Vector3::UP);
            if x.length_squared() < 0.0001 {
                x = way.cross(Vector3::RIGHT);
            }
            let x = x.normalized_or_zero();
            let basis = Basis::from_cols(x, way, x.cross(way).normalized_or_zero());
            let at = Transform3D::new(basis, camera + way * (length * 0.5) as f32);
            let capsule = query.line.clone().upcast();
            let on_line: f64 = read(fade, &k.faded);
            query.colliders(&mut space, &capsule, at, on_line, &mut wanted);
        }
        wanted
    }

    /// Eases every body towards its amount. `roots`: whose meshes, the body they were hit by, the amount.
    fn step(
        &mut self,
        fade: &Gd<Node>,
        roots: Vec<(Option<Gd<Node>>, InstanceId, f64)>,
        delta: f64,
    ) -> i64 {
        let hit: Vec<InstanceId> = roots.iter().map(|r| r.1).collect();
        for (root, collider, amount) in roots {
            let Some(root) = root.filter(|r| r.is_instance_valid()) else {
                continue;
            };
            let id = root.instance_id();
            let at = match self.fading.iter().position(|e| e.is(id)) {
                Some(at) => at,
                None => {
                    self.fading.push(Entry {
                        root,
                        collider,
                        meshes: Vec::new(),
                        amount: 0.0,
                        target: 0.0,
                    });
                    self.fading.len() - 1
                }
            };
            let entry = &mut self.fading[at];
            entry.collect();
            entry.collider = collider;
            entry.target = amount;
        }
        let time: f64 = read(fade, &self.keys.fade_time);
        let part = 1.0 - (-delta.max(0.0) / time.max(0.001)).exp();
        self.fading.retain_mut(|entry| {
            if !entry.root.is_instance_valid() {
                return false;
            }
            if !hit.contains(&entry.collider) {
                entry.target = 0.0;
            }
            let mut amount = entry.amount + (entry.target - entry.amount) * part;
            if (amount - entry.target).abs() < 0.01 {
                amount = entry.target;
            }
            entry.apply(amount);
            amount > 0.0 || entry.target > 0.0
        });
        self.fading.len() as i64
    }
}
