//! Break a rigid or skinned body with the server's part mask and seeded order.
#[cfg(feature = "figure")]
mod bake;
pub(crate) mod first_person;
use super::bodies::{GSSimRagdollBodies, meshes};
use crate::stock::Stock;
use godot::classes::{
    BoxShape3D, CollisionShape3D, MeshInstance3D, Node, Node3D, RandomNumberGenerator,
    ResourceLoader, RigidBody3D, Skeleton3D,
};
use godot::prelude::*;

type Obj = Gd<Object>;
type Mesh = Gd<MeshInstance3D>;
type Body = Gd<Node3D>;
type Rng = Gd<RandomNumberGenerator>;

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn bones_of_role(skeleton: Gd<Skeleton3D>, role: i64) -> PackedInt32Array {
        bones(&skeleton, role as i32)
    }

    #[func]
    pub(crate) fn visible_meshes(body: Gd<Node>) -> Array<Mesh> {
        visible(&body)
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    pub(crate) fn break_apart(
        body: Option<Body>,
        world: Option<Gd<Node>>,
        rules: Option<Obj>,
        direction: Vector3,
        seed: i64,
        lethal: bool,
        critical: bool,
        parts: i64,
    ) -> Option<Body> {
        let (mut body, mut world, rules) = (body?, world?, rules?);
        let mode = rules.get("mode").to::<i64>();
        if !lethal
            || mode == 0
            || parts == 0
            || (!critical && parts < 0 && rules.get("criticals_only").booleanize())
        {
            return None;
        }
        let mut rng = RandomNumberGenerator::new_gd();
        rng.set_seed(seed as u64);
        let along = if direction.length_squared() > 0.0001 {
            direction.normalized()
        } else {
            Vector3::ZERO
        };
        let mut class = ResourceLoader::singleton()
            .load("res://addons/gs_player_char/nodes/gs_player_body_break.gd")?;
        let root = body.clone().upcast::<Node>();
        let mut skin = Vec::new();
        let mut skeleton = None;
        for mesh in meshes(&root, false).iter_shared() {
            if mesh.get_skin().is_none() {
                continue;
            }
            let path = mesh.get_skeleton_path();
            if path.is_empty() {
                continue;
            }
            let Some(sk) = mesh
                .get_node_or_null(&path)
                .and_then(|n| n.try_cast::<Skeleton3D>().ok())
            else {
                continue;
            };
            if skeleton.as_ref().is_some_and(|old| old != &sk) {
                continue;
            }
            skeleton = Some(sk);
            skin.push(mesh);
        }
        if let Some(skeleton) = skeleton {
            return skinned(
                &mut class, &mut world, &rules, skeleton, &skin, along, &mut rng, parts, mode,
            );
        }
        let names = rules.get("limb_names").to::<PackedStringArray>();
        let mut chosen = visible(&root)
            .iter_shared()
            .filter(|mesh| {
                mode == 2
                    || if parts > 0 {
                        part(mesh, &root) & parts != 0
                    } else {
                        limb(mesh, &root, &names)
                    }
            })
            .collect::<Vec<_>>();
        if mode != 2 && parts < 0 {
            shuffle(&mut chosen, &mut rng);
            chosen.truncate(rules.get("limbs").to::<i64>().max(0) as usize);
        }
        if chosen.is_empty() {
            return None;
        }
        let mut made = make(&mut class, &mut world, &rules)?;
        let centre = body.get_global_position() + Vector3::UP;
        for mut mesh in chosen {
            add(&mut made, &mesh, centre, along, &mut rng);
            mesh.set_visible(false);
        }
        if mode == 2 {
            body.set_visible(false);
        }
        Some(made)
    }

    #[func]
    fn add_piece(mut made: Body, source: Mesh, centre: Vector3, along: Vector3, mut rng: Rng) {
        add(&mut made, &source, centre, along, &mut rng)
    }
}

fn make(
    class: &mut Gd<godot::classes::Resource>,
    world: &mut Gd<Node>,
    rules: &Obj,
) -> Option<Body> {
    let mut made = class.call("new", &[]).try_to::<Body>().ok()?;
    made.set_name("BodyBreak");
    made.set("rules", &rules.to_variant());
    world.add_child(&made);
    Some(made)
}

pub(crate) fn visible(root: &Gd<Node>) -> Array<Mesh> {
    static WORN: Stock = Stock::new("gs_humanoid_worn.gd", &[]);
    fn collect(node: &Gd<Node>, out: &mut Array<Mesh>) {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
            && mesh.is_visible()
            && mesh.get_mesh().is_some()
            && mesh.get_skin().is_none()
        {
            out.push(&mesh);
        }
        for child in node.get_children().iter_shared() {
            if child.has_meta("gs_stump") || WORN.extends(&child.clone().upcast::<Object>()) {
                continue;
            }
            if let Ok(spatial) = child.clone().try_cast::<Node3D>()
                && (!spatial.is_visible() || spatial.get("top_level").booleanize())
            {
                continue;
            }
            collect(&child, out);
        }
    }
    let mut out = Array::new();
    collect(root, &mut out);
    out
}

fn shuffle<T>(items: &mut [T], rng: &mut Rng) {
    for i in (1..items.len()).rev() {
        items.swap(i, rng.randi_range(0, i as i32) as usize);
    }
}

pub(super) fn role(name: &str) -> i32 {
    let name = name.to_lowercase().replace(['_', ' ', '.'], "-");
    if name.contains("head") || name.contains("skull") {
        return 1;
    }
    let left = name.contains("left") || name.ends_with("-l") || name.starts_with("l-");
    let right = name.contains("right") || name.ends_with("-r") || name.starts_with("r-");
    if left == right {
        return 0;
    }
    let side = i32::from(right);
    if ["arm", "hand", "shoulder", "elbow"]
        .iter()
        .any(|term| name.contains(term))
    {
        return 2 + side;
    }
    if ["leg", "foot", "thigh", "shin", "knee"]
        .iter()
        .any(|term| name.contains(term))
    {
        return 4 + side;
    }
    0
}

fn part(mesh: &Mesh, root: &Gd<Node>) -> i64 {
    let mut next = Some(mesh.clone().upcast::<Node>());
    while let Some(node) = next {
        if &node == root {
            break;
        }
        let role = role(&node.get_name().to_string());
        if role != 0 {
            return 1 << (role - 1);
        }
        next = node.get_parent();
    }
    0
}

fn limb(mesh: &Mesh, root: &Gd<Node>, names: &PackedStringArray) -> bool {
    let mut next = Some(mesh.clone().upcast::<Node>());
    while let Some(node) = next {
        let lower = node.get_name().to_string().to_lowercase();
        if names
            .as_slice()
            .iter()
            .any(|s| !s.is_empty() && lower.contains(&s.to_string().to_lowercase()))
        {
            return true;
        }
        if &node == root {
            break;
        }
        next = node.get_parent();
    }
    false
}

fn bones(skeleton: &Gd<Skeleton3D>, wanted: i32) -> PackedInt32Array {
    let mut out = PackedInt32Array::new();
    for pass in 0..2 {
        for bone in 0..skeleton.get_bone_count() {
            if out.as_slice().contains(&bone) {
                continue;
            }
            let mut found = pass == 0 && role(&skeleton.get_bone_name(bone).to_string()) == wanted;
            let mut parent = skeleton.get_bone_parent(bone);
            while !found && parent >= 0 {
                found = out.as_slice().contains(&parent);
                parent = skeleton.get_bone_parent(parent);
            }
            if found {
                out.push(bone);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn skinned(
    class: &mut Gd<godot::classes::Resource>,
    world: &mut Gd<Node>,
    rules: &Obj,
    mut skeleton: Gd<Skeleton3D>,
    meshes: &[Mesh],
    along: Vector3,
    rng: &mut Rng,
    parts: i64,
    mode: i64,
) -> Option<Body> {
    let names = rules.get("limb_names").to::<PackedStringArray>();
    let told = parts > 0 && mode != 2;
    let mut groups = Vec::new();
    for (i, name) in ["head", "arm", "arm", "leg", "leg"].into_iter().enumerate() {
        if told && parts & (1 << i) == 0 {
            continue;
        }
        if !names.as_slice().iter().any(|n| *n == name) {
            continue;
        }
        let group = bones(&skeleton, i as i32 + 1);
        if !group.is_empty() {
            groups.push(group);
        }
    }
    shuffle(&mut groups, rng);
    let count = if told || mode == 2 {
        groups.len()
    } else {
        (rules.get("limbs").to::<i64>().max(0) as usize).min(groups.len())
    };
    if count == 0 {
        return None;
    }
    let mut made = make(class, world, rules)?;
    let mut centre = Vector3::ZERO;
    for group in &groups {
        centre += skeleton.get_global_transform() * skeleton.get_bone_global_pose(group[0]).origin;
    }
    centre /= groups.len() as f32;
    for group in groups.into_iter().take(count) {
        for mesh in meshes {
            #[cfg(feature = "figure")]
            if let Some(baked) = bake::bake(mesh, &skeleton, &group, rules.get("cap_color").to()) {
                bake::stump(&mut skeleton, &group, &baked);
                add(&mut made, &baked, centre, along, rng);
                baked.free();
            }
        }
        for &bone in group.as_slice() {
            let parent = skeleton.get_bone_parent(bone);
            if parent < 0 || !group.as_slice().contains(&parent) {
                skeleton.set_bone_pose_scale(bone, Vector3::ONE * 0.001);
            }
        }
    }
    Some(made)
}

fn add(made: &mut Body, source: &Mesh, centre: Vector3, along: Vector3, rng: &mut Rng) {
    let Some(resource) = source.get_mesh() else {
        return;
    };
    let Ok(rules) = made.get("rules").try_to::<Obj>() else {
        return;
    };
    let at = if source.is_inside_tree() {
        source.get_global_transform()
    } else {
        source.get_transform()
    };
    let mut part = RigidBody3D::new_alloc();
    part.set_collision_layer(0);
    part.set_collision_mask(rules.get("collision_mask").to::<i64>() as u32);
    made.add_child(&part);
    part.set_global_transform(Transform3D::new(at.basis.orthonormalized(), at.origin));
    let mut copy = MeshInstance3D::new_alloc();
    copy.set_mesh(&resource);
    copy.set_material_override(source.get_material_override().as_ref());
    for i in 0..source.get_surface_override_material_count() {
        copy.set_surface_override_material(i, source.get_surface_override_material(i).as_ref());
    }
    let scale = at.basis.get_scale();
    copy.set_scale(scale);
    part.add_child(&copy);
    let bounds = resource.get_aabb();
    let mut shape = CollisionShape3D::new_alloc();
    let mut box_ = BoxShape3D::new_gd();
    box_.set_size((bounds.size * scale).abs().coord_max(Vector3::ONE * 0.05));
    shape.set_shape(&box_);
    shape.set_position(bounds.center() * scale);
    part.add_child(&shape);
    let mut away = at.origin - centre;
    away = if away.length_squared() > 0.0001 {
        away.normalized()
    } else {
        Vector3::UP
    };
    let jitter = Vector3::new(
        rng.randf_range(-1.0, 1.0),
        rng.randf_range(-0.5, 1.0),
        rng.randf_range(-1.0, 1.0),
    );
    let number = |name: &str| rules.get(name).to::<f32>();
    part.set_linear_velocity(
        (away + jitter * 0.4).normalized() * number("force")
            + along * number("push")
            + Vector3::UP * number("lift"),
    );
    let spin = Vector3::new(
        rng.randf_range(-1.0, 1.0),
        rng.randf_range(-1.0, 1.0),
        rng.randf_range(-1.0, 1.0),
    );
    part.set_angular_velocity(spin * number("spin"));
    made.get("_pieces")
        .to::<Array<Gd<RigidBody3D>>>()
        .push(&part);
    made.get("_sizes").to::<Array<Vector3>>().push(scale);
}
