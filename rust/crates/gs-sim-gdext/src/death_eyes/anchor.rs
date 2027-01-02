//! The death camera takes its offset from the unhidden body and restores every mesh on release.
use super::{GSSimDeathEyes, GSSimHideHead};
use crate::stock::Stock;
use godot::classes::{
    Camera3D, Engine, Mesh, MeshInstance3D, Node, Node3D, PhysicsRayQueryParameters3D, RigidBody3D,
    Skeleton3D, Time,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Body = Gd<Node3D>;
static EYES: Stock = Stock::new(
    "fc_death_eyes.gd",
    &["ready_body", "start", "stop", "running"],
);
static RAGDOLL: Stock = Stock::new("gs_player_ragdoll.gd", &["skeleton_copy"]);

fn meshes(node: &Gd<Node>) -> impl Iterator<Item = Gd<MeshInstance3D>> {
    node.find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
        .filter_map(|n| n.try_cast::<MeshInstance3D>().ok())
        .collect::<Vec<_>>()
        .into_iter()
}
fn head(body: Option<Body>) -> Vector3 {
    let Some(body) = body else {
        return Vector3::INF;
    };
    for node in body
        .find_children_ex("*")
        .type_("Skeleton3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let sk = node.cast::<Skeleton3D>();
        let bone = sk.find_bone("Head");
        if bone >= 0 {
            return sk.get_global_transform() * sk.get_bone_global_pose(bone).origin;
        }
    }
    body.find_child_ex("head*")
        .owned(false)
        .done()
        .and_then(|n| n.try_cast::<Node3D>().ok())
        .map_or(Vector3::INF, |n| n.get_global_position())
}
pub(crate) fn ready(view: &mut Obj, victim: &mut Obj) {
    if EYES.own(view) & 1 != 0 {
        view.call("ready_body", vslice![*victim]);
        return;
    }
    crate::fc_client::recoil::death::body::whole(victim);
    let mut crest = view.get("_crest").to::<Array<Gd<Mesh>>>();
    crest.clear();
    if let Ok(node) = victim.get("_crest").try_to::<Gd<Node>>()
        && node.is_instance_valid()
    {
        for mesh in meshes(&node).chain(node.clone().try_cast::<MeshInstance3D>().ok()) {
            if let Some(resource) = mesh.get_mesh() {
                crest.push(&resource);
            }
        }
    }
    let at = head(victim.get("body_mesh").try_to().ok());
    view.set("_head", &at.to_variant());
}

fn hide(view: &Obj, body: &Body, only: Option<&Array<Gd<Mesh>>>) {
    let mut hidden = view.get("_hidden").to::<VarDictionary>();
    for mut mesh in meshes(&body.clone().upcast()) {
        if hidden.contains_key(&mesh)
            || !mesh.is_visible()
            || only.is_some_and(|list| mesh.get_mesh().is_none_or(|m| !list.contains(&m)))
        {
            continue;
        }
        let shadow = mesh.get("cast_shadow");
        hidden.set(&mesh, &varray![true, &shadow]);
        if shadow.to::<i64>() == 0 {
            mesh.set_visible(false);
        } else {
            mesh.set("cast_shadow", &3i64.to_variant());
        }
    }
}
fn piece(broke: Option<&Body>, head: Vector3) -> Option<Body> {
    let mut best = None;
    let mut near = 0.22f32.powi(2);
    for node in broke?.get_children().iter_shared() {
        let Ok(part) = node.try_cast::<RigidBody3D>() else {
            continue;
        };
        let distance = part.get_global_position().distance_squared_to(head);
        if distance < near {
            near = distance;
            best = Some(part.upcast());
        }
    }
    best
}
fn skeleton(rag: &Body) -> Option<Gd<Skeleton3D>> {
    if !RAGDOLL.extends(rag) || RAGDOLL.own(rag) != 0 {
        return rag.clone().call("skeleton_copy", &[]).try_to().ok();
    }
    rag.get("_skel").try_to().ok()
}
fn hide_bone(view: &mut Obj, sk: &mut Gd<Skeleton3D>) {
    for name in ["Neck", "Head"] {
        let bone = sk.find_bone(name);
        if bone < 0 {
            continue;
        }
        let mut hider = GSSimHideHead::new_alloc();
        hider.set_name("HideHead");
        hider.bind_mut().bone = bone;
        sk.add_child(&hider);
        view.set("_hider", &hider.to_variant());
        break;
    }
}

pub(crate) fn start(
    view: &mut Obj,
    camera: Option<Gd<Camera3D>>,
    broke: Option<Body>,
    mut rag: Option<Body>,
    seconds: f64,
    headshot: bool,
) -> bool {
    if EYES.own(view) & 2 != 0 {
        return view
            .call("start", vslice![camera, broke, rag, seconds, headshot])
            .booleanize();
    }
    let Some(mut camera) = camera.filter(|camera| camera.is_inside_tree()) else {
        return false;
    };
    let head = view.get("_head").to::<Vector3>();
    if !head.is_finite() {
        return false;
    }
    let basis = camera.get_global_basis().orthonormalized();
    let mut level = basis.col_a();
    level.y = 0.;
    let ahead = Vector3::UP.cross(level.normalized_or_zero());
    let mut eye = Transform3D::new(basis, head + Vector3::UP * 0.08 + ahead * 0.1);
    let part = piece(broke.as_ref(), head);
    let (anchor, bone, at) = if let Some(piece) = part.as_ref() {
        let pose = piece.get_global_transform();
        hide(view, piece, None);
        eye.origin = pose.origin + Vector3::UP * 0.02 + ahead * 0.11;
        (piece.clone(), -1, pose)
    } else if let Some(rag) = rag.as_mut() {
        rag.set_process_priority(-1);
        if let Some(mut sk) = skeleton(rag).filter(|sk| sk.find_bone("Head") >= 0) {
            let bone = sk.find_bone("Head");
            let pose = sk.get_global_transform() * sk.get_bone_global_pose(bone);
            hide_bone(view, &mut sk);
            (sk.upcast(), bone, pose)
        } else {
            let Some(piece) = rag
                .get_node_or_null("Head")
                .and_then(|n| n.try_cast::<Node3D>().ok())
            else {
                return false;
            };
            hide(view, &piece, None);
            let pose = piece.get_global_transform();
            (piece, -1, pose)
        }
    } else {
        return false;
    };
    let crest = view.get("_crest").to::<Array<Gd<Mesh>>>();
    if !crest.is_empty() {
        for body in [&broke, &rag].into_iter().flatten() {
            hide(view, body, Some(&crest));
        }
    }
    view.set(
        "_bodies",
        &varray![&broke.to_variant(), &rag.to_variant()].to_variant(),
    );
    view.set("_anchor", &anchor.to_variant());
    view.set("_bone", &bone.to_variant());
    view.set("_offset", &(at.affine_inverse() * eye).to_variant());
    view.set("_before", &at.to_variant());
    view.set("_last", &at.to_variant());
    view.set(
        "_step",
        &(Engine::singleton().get_physics_frames() as i64).to_variant(),
    );
    view.set("headshot", &headshot.to_variant());
    view.set("_camera", &camera.to_variant());
    view.set("_near_was", &camera.get_near().to_variant());
    camera.set_near(0.04);
    view.set(
        "_space",
        &camera
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state())
            .to_variant(),
    );
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_collide_with_areas(false);
    view.set("_query", &query.to_variant());
    let start = Time::singleton().get_ticks_msec() as i64;
    view.set("_since_ms", &start.to_variant());
    view.set(
        "_until_ms",
        &(start + (seconds * 1000.) as i64).to_variant(),
    );
    let mut native = GSSimDeathEyes::new_gd();
    if part.is_some()
        && let Some(rag) = rag.as_ref()
    {
        native.bind_mut().keep_out(skeleton(rag));
    }
    view.set("_native", &native.to_variant());
    true
}

pub(crate) fn running(view: &mut Obj, alive: bool) -> bool {
    if EYES.own(view) & 8 != 0 {
        return view.call("running", vslice![alive]).booleanize();
    }
    if ["_camera", "_anchor"]
        .into_iter()
        .any(|name| view.get(name).try_to::<Body>().is_err())
    {
        return false;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if now >= view.get("_until_ms").to::<i64>() {
        return false;
    }
    if !alive {
        view.set("_seen_dead", &true.to_variant());
        return true;
    }
    !view.get("_seen_dead").booleanize() && now - view.get("_since_ms").to::<i64>() < 600
}

pub(crate) fn stop(view: &mut Obj) {
    if EYES.own(view) & 4 != 0 {
        view.call("stop", &[]);
        return;
    }
    if let Ok(mut camera) = view.get("_camera").try_to::<Gd<Camera3D>>()
        && camera.is_instance_valid()
    {
        camera.set_near(view.get("_near_was").to());
    }
    view.set("_anchor", &Variant::nil());
    if let Ok(mut hider) = view.get("_hider").try_to::<Gd<GSSimHideHead>>()
        && hider.is_instance_valid()
    {
        if let Some(mut sk) = hider
            .get_parent()
            .and_then(|n| n.try_cast::<Skeleton3D>().ok())
        {
            sk.remove_child(&hider);
            let bone = hider.bind().bone;
            let bone_pose_scale = sk.get_bone_pose_scale(bone);
            sk.set_bone_pose_scale(bone, bone_pose_scale);
        }
        hider.queue_free();
    }
    view.set("_hider", &Variant::nil());
    let mut hidden = view.get("_hidden").to::<VarDictionary>();
    for (node, old) in hidden.iter_shared() {
        if let Ok(mut mesh) = node.try_to::<Gd<MeshInstance3D>>()
            && mesh.is_instance_valid()
        {
            let bits = old.to::<VarArray>();
            mesh.set_visible(bits.at(0).booleanize());
            mesh.set("cast_shadow", &bits.at(1));
        }
    }
    let mut bodies = view.get("_bodies").to::<VarArray>();
    let crest = view.get("_crest").to::<Array<Gd<Mesh>>>();
    if !crest.is_empty() {
        for value in bodies.iter_shared() {
            if let Ok(body) = value.try_to::<Gd<Node>>()
                && body.is_instance_valid()
            {
                for mut mesh in meshes(&body) {
                    if mesh.get_mesh().is_some_and(|m| crest.contains(&m))
                        && mesh.get("cast_shadow").to::<i64>() == 3
                    {
                        mesh.set("cast_shadow", &1i64.to_variant());
                    }
                }
            }
        }
    }
    bodies.clear();
    hidden.clear();
}

#[godot_api(secondary)]
impl GSSimDeathEyes {
    #[func]
    fn head_at(body: Option<Body>) -> Vector3 {
        head(body)
    }
    #[func]
    fn ready_body(mut view: Obj, mut victim: Obj) {
        let _entered = crate::stock::entered(&view, "ready_body");
        ready(&mut view, &mut victim);
    }
    #[func]
    fn start_view(
        mut view: Obj,
        camera: Option<Gd<Camera3D>>,
        broke: Option<Body>,
        rag: Option<Body>,
        seconds: f64,
        headshot: bool,
    ) -> bool {
        let _entered = crate::stock::entered(&view, "start");
        start(&mut view, camera, broke, rag, seconds, headshot)
    }
    #[func]
    fn running(mut view: Obj, alive: bool) -> bool {
        let _entered = crate::stock::entered(&view, "running");
        running(&mut view, alive)
    }
    #[func]
    fn stop(mut view: Obj) {
        let _entered = crate::stock::entered(&view, "stop");
        stop(&mut view);
    }
}
