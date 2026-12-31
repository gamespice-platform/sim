//! Classify visible and hidden figure meshes without entering the script scanner.
use super::{GSSimRagdollBodies, meshes};
use godot::classes::{MeshInstance3D, Node, Skeleton3D};
use godot::prelude::*;
type Mesh = Gd<MeshInstance3D>;

pub(super) fn role(name: &str) -> i64 {
    let limb = crate::ragdoll::break_body::role(name);
    if limb != 0 {
        return i64::from(limb);
    }
    let name = name.to_lowercase();
    if [
        "torso", "chest", "spine", "pelvis", "hips", "trunk", "belly",
    ]
    .iter()
    .any(|term| name.contains(term))
    {
        0
    } else {
        6
    }
}

pub(super) fn role_of(figure: &Gd<Node>, mesh: &Gd<Node>) -> i64 {
    let mut at = Some(mesh.clone());
    while let Some(node) = at {
        let role = role(&node.get_name().to_string());
        if role != 6 || node == *figure {
            return role;
        }
        at = node.get_parent();
    }
    6
}

pub(super) fn skinned(meshes: &Array<Mesh>) -> Array<Mesh> {
    let mut skeleton: Option<Gd<Skeleton3D>> = None;
    let mut out = Array::new();
    for mesh in meshes.iter_shared() {
        let path = mesh.get_skeleton_path();
        if mesh.get_skin().is_none() || path.is_empty() {
            continue;
        }
        let Some(bones) = mesh.try_get_node_as::<Skeleton3D>(&path) else {
            continue;
        };
        if skeleton.as_ref().is_some_and(|s| s != &bones) {
            continue;
        }
        skeleton = Some(bones);
        out.push(&mesh);
    }
    out
}

fn centre(mesh: &Mesh) -> Vector3 {
    mesh.get_global_transform() * mesh.get_aabb().center()
}

pub(super) fn groups(figure: &Gd<Node>, meshes: &Array<Mesh>) -> VarDictionary {
    group(meshes, |mesh| role_of(figure, &mesh.clone().upcast()))
}
pub(super) fn group(meshes: &Array<Mesh>, role_of: impl Fn(&Mesh) -> i64) -> VarDictionary {
    let mut groups = Vec::<(i64, Array<Mesh>)>::new();
    let mut others = Vec::new();
    for mesh in meshes.iter_shared() {
        let role = role_of(&mesh);
        if role == 6 {
            others.push(mesh);
            continue;
        }
        if let Some((_, list)) = groups.iter_mut().find(|(r, _)| *r == role) {
            list.push(&mesh);
        } else {
            let mut list = Array::new();
            list.push(&mesh);
            groups.push((role, list));
        }
    }
    for mesh in others {
        if groups.is_empty() {
            groups.push((0, Array::new()));
        }
        let at = centre(&mesh);
        let mut best = 0;
        let mut distance = f32::INFINITY;
        for (index, (_, list)) in groups.iter().enumerate() {
            for other in list.iter_shared() {
                let d = at.distance_squared_to(centre(&other));
                if d < distance {
                    distance = d;
                    best = index;
                }
            }
        }
        groups[best].1.push(&mesh);
    }
    let mut out = VarDictionary::new();
    for (role, list) in groups {
        out.set(role, &list);
    }
    out
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn scan(figure: Gd<Node>, hidden: bool, skin: bool) -> Array<Mesh> {
        let found = meshes(&figure, hidden);
        if skin { skinned(&found) } else { found }
    }
    #[func]
    fn role_of_name(name: GString) -> i64 {
        role(&name.to_string())
    }
    #[func]
    fn role_of(figure: Gd<Node>, mesh: Gd<Node>) -> i64 {
        role_of(&figure, &mesh)
    }
    #[func]
    fn group_by_role(figure: Gd<Node>, meshes: Array<Mesh>) -> VarDictionary {
        groups(&figure, &meshes)
    }
}
