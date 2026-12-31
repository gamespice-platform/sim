//! The shared cut meshes and the instance-local stump and flying body.
mod mesh;
use super::{GSSimNpcLimbs, gore, number};
use godot::classes::{
    BoneAttachment3D, BoxShape3D, CapsuleMesh, CollisionShape3D, CpuParticles3D, DisplayServer,
    MeshInstance3D, Node, Node3D, RigidBody3D, Script, Skeleton3D, Time,
    cpu_particles_3d::{Parameter, ParticleFlags},
};
use godot::prelude::*;

const GROUP: &str = "gs_npc_gibs";
const UNTIL: &str = "gs_npc_gib_until";

fn script() -> Option<Gd<Script>> {
    godot::tools::try_load("res://addons/gs_npc/view/gs_npc_gibs.gd").ok()
}

fn drawn() -> bool {
    DisplayServer::singleton().get_name() != "headless"
}

fn level() -> i64 {
    gore().map_or(0, |g| {
        g.get("level")
            .to::<i64>()
            .min(g.get("view_cap").to::<i64>())
    })
}

struct Style {
    throw: f32,
    lift: f32,
    spin: f32,
    spread: f32,
    amount: f32,
    speed: f32,
}
fn style(id: i64) -> Style {
    let (throw, lift, spin, spread, amount, speed) = match id {
        1 => (1., 1.2, 3., 18., 0.8, 1.4),
        2 => (1.8, 2.2, 6., 50., 1.8, 1.2),
        3 => (0.45, 1., 2., 35., 1., 0.6),
        4 => (1.4, 5., 9., 80., 1.6, 1.),
        _ => (1., 2.5, 4., 55., 1., 1.),
    };
    Style {
        throw,
        lift,
        spin,
        spread,
        amount,
        speed,
    }
}

fn streak() -> Option<Gd<CapsuleMesh>> {
    let mut gibs = script()?;
    if let Ok(mesh) = gibs.get("_streak_mesh").try_to::<Gd<CapsuleMesh>>() {
        return Some(mesh);
    }
    let mut mesh = CapsuleMesh::new_gd();
    mesh.set_radius(0.011);
    mesh.set_height(0.085);
    mesh.set_radial_segments(5);
    mesh.set_rings(1);
    if let Ok(mat) = gibs
        .call("flesh_material", &[])
        .try_to::<Gd<godot::classes::Material>>()
    {
        mesh.set_material(&mat);
    }
    gibs.set("_streak_mesh", &mesh.to_variant());
    Some(mesh)
}

fn blood(burst: bool, dir: Vector3, style: &Style) -> Gd<CpuParticles3D> {
    let mut p = CpuParticles3D::new_alloc();
    let scale = if level() >= 3 { 2. } else { 1. };
    let count = if burst { 40. * style.amount } else { 10. };
    p.set_amount(((count * scale) as i32).max(4));
    p.set_lifetime(if burst { 0.9 } else { 0.8 });
    p.set_one_shot(burst);
    p.set_explosiveness_ratio(if burst { 0.95 } else { 0. });
    p.set_use_local_coordinates(false);
    p.set_direction(if dir.length() > 0.01 {
        (dir.normalized() + Vector3::UP * 0.3).normalized()
    } else {
        Vector3::UP
    });
    p.set_spread(if burst { style.spread } else { 25. });
    p.set_param_min(
        Parameter::INITIAL_LINEAR_VELOCITY,
        style.speed * if burst { 2. } else { 0.2 },
    );
    p.set_param_max(
        Parameter::INITIAL_LINEAR_VELOCITY,
        style.speed * if burst { 6. } else { 1. },
    );
    p.set_gravity(Vector3::new(0., -9.8, 0.));
    p.set_particle_flag(ParticleFlags::ALIGN_Y_TO_VELOCITY, true);
    p.set_param_min(Parameter::SCALE, 0.4);
    p.set_param_max(Parameter::SCALE, 1.5);
    if let Some(mesh) = streak() {
        p.set_mesh(&mesh);
    }
    p
}

fn radius(def: &VarDictionary) -> f32 {
    (number(def.get("radius"), 0.3) * 0.55).clamp(0.07, 0.2) as f32
}

fn cut_face(r: f32, dir: Vector3) -> Gd<Node3D> {
    let mut cut = Node3D::new_alloc();
    let variant = godot::global::randi() % 4;
    let tilt = Vector3::UP.angle_to(dir);
    let axis = Vector3::UP.cross(dir);
    let turn = Basis::from_axis_angle(
        if axis.length() > 0.001 {
            axis.normalized()
        } else {
            Vector3::RIGHT
        },
        tilt,
    );
    let roll = Basis::from_axis_angle(
        Vector3::UP,
        godot::global::randf() as f32 * std::f32::consts::TAU,
    );
    cut.set_transform(Transform3D::new(
        turn * roll * Basis::from_scale(Vector3::ONE * r),
        Vector3::ZERO,
    ));
    if let Some(mut gibs) = script() {
        for (part, material, height) in [
            ("collar", "flesh_material", 0.),
            ("face", "flesh_material", 0.),
            ("muscle", "muscle_material", 0.02),
            ("bone", "bone_material", 0.06),
            ("marrow", "marrow_material", 0.085),
        ] {
            let mat = gibs.call(material, &[]);
            if let Ok(mesh) = gibs
                .call(
                    "_cap_part",
                    vslice![variant as i64, part, mat, Vector3::new(0., height, 0.)],
                )
                .try_to::<Gd<MeshInstance3D>>()
            {
                cut.add_child(&mesh);
            }
        }
    }
    cut
}

fn stump(
    sk: &mut Gd<Skeleton3D>,
    root: i32,
    def: &VarDictionary,
    drip: bool,
) -> Option<Gd<Node3D>> {
    if !drawn() {
        return None;
    }
    let parent = sk.get_bone_parent(root);
    if parent < 0 {
        return None;
    }
    let mut att = BoneAttachment3D::new_alloc();
    att.set_name(&format!("Stump_{}", sk.get_bone_name(root)));
    sk.add_child(&att);
    att.set_bone_idx(parent);
    let at =
        sk.get_bone_global_rest(parent).affine_inverse() * sk.get_bone_global_rest(root).origin;
    let r = radius(def);
    let dir = if at.length() > 0.001 {
        at.normalized()
    } else {
        Vector3::UP
    };
    let mut face = cut_face(r, dir);
    face.set_position(at + dir * r * 0.45);
    att.add_child(&face);
    if drip {
        let mut p = blood(false, Vector3::ZERO, &style(0));
        p.set_position(at);
        att.add_child(&p);
        p.set_emitting(true);
        let id = p.instance_id();
        if let Some(mut timer) = sk.get_tree().and_then(|mut t| t.create_timer(4.)) {
            timer.connect(
                "timeout",
                &Callable::from_fn("stop_gib_drip", move |_| {
                    if let Ok(mut p) = Gd::<CpuParticles3D>::try_from_instance_id(id) {
                        p.set_emitting(false);
                    }
                    Ok(Variant::nil())
                }),
            );
        }
    }
    Some(att.upcast())
}

fn body(sk: &Gd<Skeleton3D>, cap: usize) -> Option<Gd<RigidBody3D>> {
    let tree = sk.get_tree()?;
    let mut world = tree
        .get_current_scene()
        .or_else(|| tree.get_root().map(|root| root.upcast()))?;
    let mut reuse = None;
    if cap > 0 {
        let live: Vec<_> = tree
            .get_nodes_in_group(GROUP)
            .iter_shared()
            .filter(|n| !n.is_queued_for_deletion())
            .collect();
        let count = (live.len() + 1).saturating_sub(cap);
        for mut old in live.into_iter().take(count) {
            if reuse.is_none()
                && let Ok(mut gib) = old.clone().try_cast::<RigidBody3D>()
            {
                for mut child in gib.get_children().iter_shared() {
                    gib.remove_child(&child);
                    child.queue_free();
                }
                reuse = Some(gib);
            } else {
                old.queue_free();
            }
        }
    }
    if let Some(gib) = reuse {
        world.move_child(&gib, -1);
        return Some(gib);
    }
    let mut gib = RigidBody3D::new_alloc();
    gib.add_to_group(GROUP);
    gib.set_collision_layer(0);
    gib.set_collision_mask(1);
    world.add_child(&gib);
    Some(gib)
}

fn expire(gib: &mut Gd<RigidBody3D>, life: f64) {
    let until = Time::singleton().get_ticks_msec() as i64 + (life * 1000.) as i64;
    gib.set_meta(UNTIL, &until.to_variant());
    let id = gib.instance_id();
    if let Some(mut timer) = gib.get_tree().and_then(|mut t| t.create_timer(life)) {
        timer.connect(
            "timeout",
            &Callable::from_fn("expire_gib", move |_| {
                if let Ok(mut gib) = Gd::<RigidBody3D>::try_from_instance_id(id)
                    && gib.has_meta(UNTIL)
                    && gib.get_meta(UNTIL).to::<i64>() == until
                {
                    gib.queue_free();
                }
                Ok(Variant::nil())
            }),
        );
    }
}

fn spawn(
    sk: &Gd<Skeleton3D>,
    model: &Gd<Node>,
    key: &GString,
    root: i32,
    limb: &StringName,
    def: &VarDictionary,
    joint: Vector3,
    impulse: Vector3,
) -> Option<Gd<Node3D>> {
    if !drawn() {
        return None;
    }
    let mut cache = script()?.get("_mesh_cache").to::<VarDictionary>();
    let mesh = mesh::limb(sk, model, root, key, &mut cache);
    if level() < 2 {
        return None;
    }
    let gore = gore()?;
    let mut gib = body(sk, gore.get("max_gibs").to::<i64>().max(0) as usize)?;
    gib.set_name(&format!("Gib_{limb}"));
    gib.set_sleeping(false);
    gib.set_mass(number(def.get("gib_mass"), 20.) as f32);
    gib.set_global_transform(Transform3D::new(
        sk.get_global_basis().orthonormalized(),
        joint,
    ));
    if let Some(mesh) = mesh {
        let mut mi = MeshInstance3D::new_alloc();
        mi.set_mesh(&mesh);
        gib.add_child(&mi);
        let aabb = mesh.get_aabb();
        let mut shape = BoxShape3D::new_gd();
        let size = aabb.size;
        shape.set_size(Vector3::new(size.x.max(0.1), size.y.max(0.1), size.z.max(0.1)) * 0.7);
        let mut cs = CollisionShape3D::new_alloc();
        cs.set_shape(&shape);
        cs.set_position(aabb.center());
        gib.add_child(&cs);
    }
    let par = sk.get_bone_parent(root);
    let out = if par >= 0 {
        sk.get_bone_global_rest(root).origin - sk.get_bone_global_rest(par).origin
    } else {
        Vector3::UP
    };
    gib.add_child(&cut_face(
        radius(def),
        if out.length() > 0.001 {
            -out.normalized()
        } else {
            Vector3::DOWN
        },
    ));
    let style = style(gore.get("hit_style").to());
    let scatter = style.spread / 55.;
    let random = |a: f32, b: f32| godot::global::randf_range(a as f64, b as f64) as f32;
    gib.set_linear_velocity(
        impulse * style.throw
            + Vector3::new(
                random(-1., 1.) * scatter,
                style.lift * random(0.8, 1.2),
                random(-1., 1.) * scatter,
            ),
    );
    let spin = style.spin;
    gib.set_angular_velocity(Vector3::new(
        random(-spin, spin),
        random(-spin, spin),
        random(-spin, spin),
    ));
    let mut spray = blood(true, impulse, &style);
    gib.add_child(&spray);
    spray.set_emitting(true);
    expire(&mut gib, number(def.get("gib_seconds"), 14.));
    Some(gib.upcast())
}

pub(crate) fn cut(
    mut sk: Gd<Skeleton3D>,
    model: &Gd<Node>,
    key: &GString,
    limb: &StringName,
    def: &VarDictionary,
    impulse: Vector3,
    silent: bool,
) -> Vector3 {
    let Some(first) = def
        .get("bones")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .and_then(|bones| bones.get(0))
    else {
        return Vector3::INF;
    };
    let root = sk.find_bone(&first.stringify());
    if root < 0 {
        return Vector3::INF;
    }
    let joint = sk.get_global_transform() * sk.get_bone_global_pose(root).origin;
    if !silent {
        spawn(&sk, model, key, root, limb, def, joint, impulse);
    }
    if let Some(script) = script() {
        let mut cache = script.get("_collapse_cache").to::<VarDictionary>();
        mesh::collapse(&mut sk, model, root, 2., &mut cache);
    }
    stump(&mut sk, root, def, !silent && level() >= 2);
    joint
}

#[godot_api(secondary)]
impl GSSimNpcLimbs {
    #[func]
    fn blood(burst: bool, dir: Vector3, id: i64) -> Gd<CpuParticles3D> {
        blood(burst, dir, &style(id))
    }
    #[func]
    fn cut_face(r: f64, dir: Vector3) -> Gd<Node3D> {
        cut_face(r as f32, dir)
    }
    #[func]
    fn spawn_gib(
        sk: Gd<Skeleton3D>,
        model: Gd<Node>,
        key: GString,
        root: i32,
        limb: StringName,
        def: VarDictionary,
        joint: Vector3,
        impulse: Vector3,
    ) -> Option<Gd<Node3D>> {
        spawn(&sk, &model, &key, root, &limb, &def, joint, impulse)
    }
    #[func]
    fn add_stump(
        mut sk: Gd<Skeleton3D>,
        root: i32,
        def: VarDictionary,
        drip: bool,
    ) -> Option<Gd<Node3D>> {
        stump(&mut sk, root, &def, drip)
    }
    #[func]
    fn cut(
        sk: Gd<Skeleton3D>,
        model: Gd<Node>,
        key: GString,
        limb: StringName,
        def: VarDictionary,
        impulse: Vector3,
        silent: bool,
    ) -> Vector3 {
        cut(sk, &model, &key, &limb, &def, impulse, silent)
    }
}
