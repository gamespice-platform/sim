//! Transfer a fitted outfit to a copied skeleton. Both skeletons share their bone order and rest pose.
use super::GSSimWornPose;
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, Node3D, Script, Skeleton3D};
use godot::prelude::*;
type Worn = Gd<Node3D>;
type Skel = Gd<Skeleton3D>;
const CLASS: &str = "res://addons/gs_player_char/nodes/gs_humanoid_worn.gd";
static WORN: Stock = Stock::new("gs_humanoid_worn.gd", &["follow", "_to_native", "_stand"]);

fn bind(worn: &Worn) -> Option<Gd<GSSimWornPose>> {
    let mut native = GSSimWornPose::new_gd();
    let ids = worn
        .get("_nodes")
        .to::<Array<Worn>>()
        .iter_shared()
        .map(|node| node.instance_id().to_i64())
        .collect::<PackedInt64Array>();
    let mut fit = native.bind_mut();
    fit.kit(
        worn.get("_read").to(),
        worn.get("_read_parent").to(),
        worn.get("_thighs").to(),
        worn.get("_kit_feet").to(),
        worn.get("_kit_centre").to(),
        worn.get("_kit_ankle").to(),
    );
    let ok = fit.model(
        ids,
        worn.get("_bone").to(),
        worn.get("_rest").to(),
        worn.get("_parent").to(),
        worn.get("_kit").to(),
        worn.get("_undo").to(),
        worn.get("_facing").to(),
        worn.get("_size").to(),
        worn.get("_hips").to(),
        PackedVector3Array::from(
            &[
                worn.get("_hips_off").to::<Vector3>(),
                worn.get("_centre").to::<Vector3>(),
            ][..],
        ),
        worn.get("_soles").to(),
        worn.get("_sole_at")
            .to::<Array<Vector3>>()
            .iter_shared()
            .collect(),
        worn.get("_sole_rest").to(),
    );
    drop(fit);
    ok.then_some(native)
}
pub(crate) fn follow(worn: &mut Worn, sk: Skel) {
    if WORN.own(worn) & 1 != 0 {
        worn.call("follow", vslice![sk]);
        return;
    }
    if !worn.get("_asked").booleanize() {
        worn.set("_asked", &true.to_variant());
        let native = if WORN.own(worn) & 2 != 0 {
            worn.call("_to_native", &[])
        } else {
            bind(worn).to_variant()
        };
        worn.set("_native", &native);
    }
    if let Ok(mut native) = worn.get("_native").try_to::<Gd<GSSimWornPose>>() {
        native.bind_mut().follow(Some(sk));
    }
}
fn stand(worn: &mut Worn) {
    if WORN.own(worn) & 4 != 0 {
        worn.call("_stand", &[]);
        return;
    }
    let bones = worn.get("_bone").to::<PackedInt32Array>();
    let rest = worn.get("_rest").to::<Array<Transform3D>>();
    for (i, mut node) in worn
        .get("_nodes")
        .to::<Array<Worn>>()
        .iter_shared()
        .enumerate()
    {
        if bones[i] < 0 {
            node.set_transform(rest.at(i));
        }
    }
}
fn twin(worn: &Worn, scene: &Worn, copy: Worn) -> Option<Worn> {
    let mut nodes = Array::<Worn>::new();
    for node in worn.get("_nodes").to::<Array<Worn>>().iter_shared() {
        let path = scene.get_path_to(&node);
        let moved = copy.try_get_node_as::<Node3D>(&path)?;
        nodes.push(&moved);
    }
    let mut class = try_load::<Script>(CLASS).ok()?;
    let mut twin = class.call("new", &[]).try_to::<Worn>().ok()?;
    twin.set_name("WornModel");
    twin.set_transform(worn.get_transform());
    for field in [
        "_kit_tall",
        "_facing",
        "_size",
        "_rest",
        "_parent",
        "_kit",
        "_undo",
        "_bone",
        "_hips",
        "_hips_off",
        "_centre",
        "_read",
        "_read_parent",
        "_pose",
        "_thighs",
        "_kit_feet",
        "_kit_centre",
        "_kit_ankle",
        "_soles",
        "_sole_at",
        "_sole_rest",
    ] {
        twin.set(field, &worn.get(field));
    }
    twin.set("_nodes", &nodes.to_variant());
    twin.set("scene", &copy.to_variant());
    twin.set("live", &true.to_variant());
    twin.add_child(&copy);
    Some(twin)
}
pub(crate) fn pass(source: &Skel, target: &mut Skel, covers: &Array<Gd<MeshInstance3D>>) -> bool {
    let Some(mut worn) = source
        .get_children()
        .iter_shared()
        .find(|child| WORN.extends(child) && !child.is_queued_for_deletion())
        .and_then(|node| node.try_cast::<Node3D>().ok())
    else {
        return false;
    };
    let Ok(scene) = worn.get("scene").try_to::<Worn>() else {
        return false;
    };
    stand(&mut worn);
    let copy = scene
        .duplicate_node_ex()
        .done_or_null()
        .and_then(|node| node.try_cast::<Node3D>().ok());
    follow(&mut worn, source.clone());
    let Some(copy) = copy else { return false };
    let Some(mut twin) = twin(&worn, &scene, copy.clone()) else {
        copy.free();
        return false;
    };
    target.add_child(&twin);
    follow(&mut twin, target.clone());
    for mut mesh in covers.iter_shared() {
        mesh.set_visible(false);
    }
    true
}

#[godot_api(secondary)]
impl GSSimWornPose {
    #[func]
    fn follow_worn(mut worn: Worn, sk: Option<Skel>) {
        let _entered = crate::stock::entered(&worn, "follow");
        if let Some(sk) = sk {
            follow(&mut worn, sk);
        }
    }
    #[func]
    fn pass_on(source: Skel, mut target: Skel, covers: Array<Gd<MeshInstance3D>>) -> bool {
        pass(&source, &mut target, &covers)
    }
    #[func]
    fn stand_worn(mut worn: Worn) {
        let _entered = crate::stock::entered(&worn, "_stand");
        stand(&mut worn);
    }
}
