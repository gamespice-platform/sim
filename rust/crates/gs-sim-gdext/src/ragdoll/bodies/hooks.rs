//! Body transitions entered by the native tick and the engine's contact signal.
use super::{GSSimRagdollBodies, part, scan, skeleton};
use crate::ragdoll::{GSSimRagdollPose, pass::GSSimRagdollFade};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Engine, MeshInstance3D, Node, Node3D, RigidBody3D};
use godot::prelude::*;
type Body = Gd<Node3D>;
type Obj = Gd<Object>;
type Rigid = Gd<RigidBody3D>;
type Pose = Gd<GSSimRagdollPose>;
static BODY: Stock = Stock::new(
    "gs_player_ragdoll.gd",
    &[
        "can_yard",
        "_let_go",
        "_land",
        "freeze_all",
        "expire",
        "_note_step",
        "_arm_native",
        "_plan_native",
        "_plan_fade",
        "_offer_limbs",
        "_hand_bends",
        "_tie_native",
        "_hand_driven",
        "_process",
    ],
);

pub(in crate::ragdoll) fn stock(body: &Gd<Node>) -> bool {
    BODY.extends(body) && BODY.own(body) == 0
}
fn parts(body: &Body) -> AnyArray {
    body.get("_parts").to()
}
fn flag(body: &Body, key: &str) -> bool {
    body.get_script()
        .is_some_and(|script| script.get(key).booleanize())
}

fn carried(body: &Body, pose: Transform3D) -> Option<[Transform3D; 2]> {
    if !flag(body, "seeded") {
        return None;
    }
    let keeper = body.get("_keeper").try_to::<Pose>().ok()?;
    let keeper = keeper.bind();
    let inverse = pose.affine_inverse();
    Some([
        keeper.between_at(0, 0.) * inverse,
        keeper.between_at(0, 1.) * inverse,
    ])
}

fn forget(body: &mut Body) {
    if let Ok(mut keeper) = body.get("_keeper").try_to::<Pose>() {
        keeper.bind_mut().forget_between();
        body.set("_keeper", &Variant::nil());
        body.set("_keeper_copies", &false.to_variant());
    }
}

fn start(body: &mut Body, carried: Option<[Transform3D; 2]>) {
    forget(body);
    let mut poser = body
        .get("_poser")
        .try_to::<Pose>()
        .unwrap_or_else(|_| skeleton::plan(body));
    body.set("_keeper", &poser.to_variant());
    let mut part_of = PackedInt32Array::new();
    let mut meshes = Array::new();
    let mut rest = Array::new();
    let mut from = Array::new();
    let mut to = Array::new();
    let delta = 1.0 / Engine::singleton().get_physics_ticks_per_second() as f32;
    let seeded = flag(body, "seeded");
    for (i, part) in parts(body).iter_shared().enumerate() {
        let part = part.to::<Obj>();
        let copies = part.get("copies").to::<AnyArray>();
        let origins = part.get("copy_rest").to::<Array<Transform3D>>();
        for (j, mesh) in copies.iter_shared().enumerate() {
            part_of.push(i as i32);
            meshes.push(&mesh.to::<Body>());
            rest.push(origins.at(j));
        }
        if !seeded {
            continue;
        }
        let node = part.get("body").to::<Body>();
        let pose = node.get_global_transform();
        let old = |seconds: f32| {
            let Ok(rb) = node.clone().try_cast::<RigidBody3D>() else {
                return pose;
            };
            let local = part.get("local_centre").to::<Vector3>();
            let turn = rb.get_angular_velocity() * (-seconds);
            let basis = if turn.length_squared() > 0.0 {
                Basis::from_axis_angle(turn.normalized(), turn.length()) * pose.basis
            } else {
                pose.basis
            };
            Transform3D::new(
                basis,
                pose * local - rb.get_linear_velocity() * seconds - basis * local,
            )
        };
        from.push(carried.map_or_else(|| old(2. * delta), |v| v[0] * pose));
        to.push(carried.map_or_else(|| old(delta), |v| v[1] * pose));
    }
    let mut native = poser.bind_mut();
    native.plan_copies(part_of, meshes, rest);
    body.set("_keeper_copies", &true.to_variant());
    if seeded {
        native.seed_between(from, to);
    } else {
        native.note_between();
    }
}

pub(in crate::ragdoll) fn note(body: &mut Body) {
    if body.get("settled").booleanize() {
        if body.is_processing() {
            forget(body);
            body.set_process(false);
            if !body.get("expiring").booleanize() {
                for part in parts(body).iter_shared() {
                    let part = part.to::<Obj>();
                    let copies = part.get("copies").to::<AnyArray>();
                    let rest = part.get("copy_rest").to::<Array<Transform3D>>();
                    for (i, mesh) in copies.iter_shared().enumerate() {
                        mesh.to::<Body>().set_transform(rest.at(i));
                    }
                }
            }
        }
        return;
    }
    if !body.is_processing() {
        body.set_process(true);
    }
    let steps = body.get("_steps_noted").to::<i64>() + 1;
    body.set("_steps_noted", &steps.to_variant());
    if body.get("_keeper").is_nil() {
        start(body, None);
        if !flag(body, "seeded") {
            return;
        }
    }
    if let Ok(mut keeper) = body.get("_keeper").try_to::<Pose>() {
        keeper.bind_mut().note_between();
    }
}

pub(in crate::ragdoll) fn fade(body: &mut Body) {
    let mut fade = GSSimRagdollFade::new_gd();
    for part in parts(body).iter_shared() {
        let part = part.to::<Obj>();
        fade.bind_mut().part(
            part.get("body").to(),
            part.get("copies").to(),
            part.get("copy_rest").to(),
        );
    }
    if let Ok(sk) = body.get("_skel").try_to::<Body>() {
        fade.bind_mut()
            .skin(sk, body.get("_skel_base").to(), body.get("_skinned").to());
    }
    body.set("_fade", &fade.to_variant());
}

pub(in crate::ragdoll) fn arm(body: &mut Body) {
    let mut pose = body
        .get("_poser")
        .try_to::<Pose>()
        .unwrap_or_else(|_| skeleton::plan(body));
    if body.get("_armed").booleanize() {
        return;
    }
    let rules = body.get("rules").to::<Obj>();
    let reaction = body.get("reaction").to::<Obj>();
    let limits = PackedFloat64Array::from(
        &[
            rules.get("settle_speed").to::<f64>(),
            rules.get("settle_time").to(),
            rules.get("max_sim_time").to(),
            reaction.get("land_speed").to(),
            0.15,
            2.5,
        ][..],
    );
    let armed = pose.bind_mut().arm(
        body.get("_skel").try_to().ok(),
        body.get("_skel_base").to::<Transform3D>().affine_inverse(),
        body.get("_anchor").to(),
        rules.get("hold_walls").booleanize(),
        rules.get("collision_mask").to::<i64>() as u32,
        limits,
        body.get("_still_for").to(),
    );
    body.set("_armed", &armed.to_variant());
}

fn settle(body: &mut Body) {
    for part in parts(body).iter_shared() {
        if let Ok(mut rb) = part.to::<Obj>().get("body").try_to::<Rigid>() {
            rb.set("freeze_mode", &0i64.to_variant());
            rb.set_freeze_enabled(true);
        }
    }
    body.set("settled", &true.to_variant());
    body.emit_signal("settled_now", &[]);
}

fn become_jointed(body: &mut Body) {
    let mut parts = parts(body);
    if parts.len() != 1 || !body.is_inside_tree() {
        return;
    }
    let old = parts.at(0).to::<Obj>();
    let rb = old.get("body").to::<Rigid>();
    let v = rb.get_linear_velocity();
    let w = rb.get_angular_velocity();
    let pose = rb.get_global_transform();
    let com = pose * rb.get_center_of_mass();
    let copies = old.get("copies").to::<Array<Gd<MeshInstance3D>>>();
    let groups = scan::group(&copies, |copy| {
        copy.get_meta_ex("gs_role")
            .default(&6i64.to_variant())
            .done()
            .to::<i64>()
    });
    if !groups.contains_key(0i64) && body.get("_skel").is_nil() {
        return;
    }
    let steps = carried(body, pose);
    parts.clear();
    if body.get("_armed").booleanize()
        && let Ok(poser) = body.get("_poser").try_to::<Pose>()
    {
        body.set("_still_for", &poser.bind().still_for().to_variant());
    }
    forget(body);
    body.set("_armed", &false.to_variant());
    body.set("_poser", &Variant::nil());
    body.set("_fade", &Variant::nil());
    part::jointed(body, &groups);
    for part in parts.iter_shared() {
        let part = part.to::<Obj>();
        let mut node = part.get("body").to::<Rigid>();
        let centre = node.get_global_transform() * part.get("local_centre").to::<Vector3>();
        node.set_linear_velocity(v + w.cross(centre - com));
        node.set_angular_velocity(w);
    }
    if flag(body, "seeded") {
        start(body, steps);
    }
    body.remove_child(&rb);
    rb.free();
}

fn damp(body: &Body) {
    let value = body.get("rules").to::<Obj>().get("angular_damp");
    for part in parts(body).iter_shared() {
        if let Ok(mut rb) = part.to::<Obj>().get("body").try_to::<Rigid>() {
            rb.set("angular_damp", &value);
        }
    }
}

fn release(body: &mut Body) {
    body.set("_jointed_on_land", &false.to_variant());
    body.set("_plank_axis", &Vector3::ZERO.to_variant());
    body.set("_still_for", &0.0.to_variant());
    if body.get("_armed").booleanize()
        && let Ok(mut poser) = body.get("_poser").try_to::<Pose>()
    {
        poser.bind_mut().stir();
    }
    damp(body);
    become_jointed(body);
}

fn land(body: &mut Body, at: Vector3, strength: f64) {
    if body.get("landed").booleanize() {
        return;
    }
    body.set("landed", &true.to_variant());
    damp(body);
    if body.get("_jointed_on_land").booleanize() {
        body.set("_jointed_on_land", &false.to_variant());
        let mut native = body.get("_body_native").to::<Gd<GSSimRagdollBodies>>();
        native.call_deferred("become_jointed", vslice![*body]);
    }
    let sound = body
        .get("reaction")
        .to::<Obj>()
        .get("land_sound")
        .to::<StringName>();
    if !sound.is_empty() {
        body.emit_signal("sound", vslice![sound, at, strength]);
    }
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn contact(&self, _other: Gd<Node>, mut body: Body, part: Obj) {
        if body.get("landed").booleanize() || body.get("age").to::<f64>() < 0.25 {
            return;
        }
        let rb = part.get("body").to::<Rigid>();
        let parts = parts(&body);
        if parts.len() == 1 && rb.get_global_transform().basis.col_b().y.abs() > 0.55 {
            return;
        }
        let mut speed = f64::from(rb.get_linear_velocity().length());
        if body.get("_armed").booleanize()
            && let Ok(pose) = body.get("_poser").try_to::<Pose>()
            && let Some(index) = parts.iter_shared().position(|p| p == part.to_variant())
        {
            let before = pose.bind().last_speed(index as i32);
            if before >= 0.0 {
                speed = before;
            }
        }
        if speed
            < body
                .get("reaction")
                .to::<Obj>()
                .get("land_speed")
                .to::<f64>()
        {
            return;
        }
        let at = rb.get_global_position();
        let strength = (speed / 4.).clamp(0.3, 1.);
        // `_land` is a hook: a body script that overrides it hears the landing first.
        let node = body.clone().upcast::<Node>();
        if BODY.extends(&node) && BODY.own(&node) & (1 << 2) != 0 {
            body.call("_land", vslice![at, strength]);
        } else {
            land(&mut body, at, strength);
        }
    }
    #[func]
    fn become_jointed(&self, mut body: Body) {
        become_jointed(&mut body);
    }
    #[func]
    pub(in crate::ragdoll) fn release_plank(mut body: Body) {
        release(&mut body);
    }
    #[func]
    pub(in crate::ragdoll) fn land(mut body: Body, at: Vector3, strength: f64) {
        land(&mut body, at, strength);
    }
    #[func]
    pub(in crate::ragdoll) fn freeze_all(mut body: Body) {
        settle(&mut body);
    }
    #[func]
    fn part_nodes(body: Obj) -> Array<Body> {
        super::live::nodes(&body)
    }
    #[func]
    fn plan_fade(mut body: Body) {
        fade(&mut body);
    }
    #[func]
    fn arm_body(mut body: Body) {
        arm(&mut body);
    }
    #[func]
    fn note_step(mut body: Body) {
        note(&mut body);
    }
}
