//! `GSHumanoidOwnView.apply`: a figure seen from inside its own head. The hidden bones shrink to nothing, the hips get
//! their cap, and a copied skeleton casts the whole body's shadow. The script object keeps the state and builds the cap
//! and the copy once.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{Material, MeshInstance3D, Node, Skeleton3D};
use godot::prelude::*;
use std::rc::Rc;

use crate::names::{held, names, read, write};

names!(Keys {
    mode, shown, hide_head, shadow_layers, _mesh_layers, _shrunk, _cap, _shadow, _make_cap, _make_shadow,
    look, height, body, build, material_for, _mesh, first_person, _own, cap_colour, waist_colour,
    tell_cap = "_tell_cap",
    head = "Head",
    hips = "Hips",
    abdomen = "Abdomen",
    neck = "Neck",
    left_shoulder = "Shoulder.L",
    right_shoulder = "Shoulder.R",
    left_leg = "UpperLeg.L",
    right_leg = "UpperLeg.R",
});

thread_local! { static KEYS: Rc<Keys> = Rc::new(Keys::default()); }

const THIRD: i64 = 0;
const LEGS: i64 = 1;
/// A shrunken bone keeps a sliver of size: a zero scale has no inverse.
const GONE: Vector3 = Vector3::new(0.001, 0.001, 0.001);

fn bones(k: &Keys, skeleton: &Gd<Skeleton3D>, live: i64, headless: bool) -> Vec<i32> {
    let names: &[&StringName] = match live {
        THIRD if headless => &[&k.head],
        THIRD => &[],
        LEGS => &[&k.abdomen, &k.head],
        _ => &[&k.neck, &k.left_shoulder, &k.right_shoulder, &k.head],
    };
    names
        .iter()
        .map(|name| skeleton.find_bone(&GString::from(*name)))
        .filter(|bone| *bone >= 0)
        .collect()
}

/// Takes `node` out of the tree and frees it.
fn drop_node(mut node: Gd<Node>) {
    if let Some(mut parent) = node.get_parent() {
        parent.remove_child(&node);
    }
    node.queue_free();
}

fn cap(k: &Keys, own: &mut Gd<Object>, skeleton: &Gd<Skeleton3D>, live: i64) {
    let there = held::<MeshInstance3D>(own, &k._cap).is_some();
    if live == LEGS && there {
        return;
    }
    let at = [&k.hips, &k.abdomen, &k.left_leg, &k.right_leg]
        .map(|name| skeleton.find_bone(&GString::from(name)));
    if live == LEGS && at.iter().all(|bone| *bone >= 0) {
        let at = at.map(i64::from);
        own.call(
            &k._make_cap,
            &[
                skeleton.to_variant(),
                at[0].to_variant(),
                at[1].to_variant(),
                at[2].to_variant(),
                at[3].to_variant(),
            ],
        );
    } else if !own.get(&k._cap).is_nil() {
        let attach = held::<MeshInstance3D>(own, &k._cap).and_then(|cap| cap.get_parent());
        if let Some(attach) = attach {
            drop_node(attach);
        }
        write(own, &k._cap, Variant::nil());
    }
}

fn shadow(
    k: &Keys,
    own: &mut Gd<Object>,
    skeleton: &Gd<Skeleton3D>,
    mesh: &mut Option<Gd<MeshInstance3D>>,
    live: i64,
    shrunk: &[i32],
) {
    let wanted = live != THIRD && mesh.is_some();
    if let Some(mesh) = mesh {
        let cast = if wanted {
            ShadowCastingSetting::OFF
        } else {
            ShadowCastingSetting::ON
        };
        if mesh.get_cast_shadows_setting() != cast {
            mesh.set_cast_shadows_setting(cast);
        }
    }
    let Some(mesh) = mesh.as_ref().filter(|_| wanted) else {
        if !own.get(&k._shadow).is_nil() {
            if let Some(copy) = held::<Skeleton3D>(own, &k._shadow) {
                drop_node(copy.upcast());
            }
            write(own, &k._shadow, Variant::nil());
        }
        return;
    };
    if held::<Skeleton3D>(own, &k._shadow).is_none() {
        own.call(&k._make_shadow, &[skeleton.to_variant(), mesh.to_variant()]);
    }
    let Some(mut copy) = held::<Skeleton3D>(own, &k._shadow) else {
        return;
    };
    let layers = [
        read::<i64>(own, &k.shadow_layers),
        read::<i64>(own, &k._mesh_layers),
    ]
    .into_iter()
    .find(|layers| *layers != 0)
    .map_or_else(|| mesh.get_layer_mask(), |layers| layers as u32);
    if let Some(mut body) = copy
        .get_child(0)
        .and_then(|child| child.try_cast::<MeshInstance3D>().ok())
        && body.get_layer_mask() != layers
    {
        body.set_layer_mask(layers);
    }
    for bone in 0..skeleton.get_bone_count() {
        copy.set_bone_pose_position(bone, skeleton.get_bone_pose_position(bone));
        copy.set_bone_pose_rotation(bone, skeleton.get_bone_pose_rotation(bone));
        let scale = if shrunk.contains(&bone) {
            Vector3::ONE
        } else {
            skeleton.get_bone_pose_scale(bone)
        };
        copy.set_bone_pose_scale(bone, scale);
    }
}

/// A mesh that only casts goes on the layers of the wearer's shadow, and back when it is drawn again.
fn layers(k: &Keys, own: &mut Gd<Object>, mesh: &mut Gd<MeshInstance3D>) {
    let asked = read::<i64>(own, &k.shadow_layers) as u32;
    let kept = read::<i64>(own, &k._mesh_layers) as u32;
    let now = mesh.get_layer_mask();
    if mesh.get_cast_shadows_setting() == ShadowCastingSetting::SHADOWS_ONLY && asked != 0 {
        if now != asked {
            if kept == 0 {
                write(own, &k._mesh_layers, i64::from(now));
            }
            mesh.set_layer_mask(asked);
        }
    } else if kept != 0 {
        mesh.set_layer_mask(kept);
        write(own, &k._mesh_layers, 0_i64);
    }
}

/// Collapses, caps and shadows [param skeleton] as `own` (a `GSHumanoidOwnView`) asks, after the clip has posed it.
pub(crate) fn apply(
    own: &mut Gd<Object>,
    mut skeleton: Gd<Skeleton3D>,
    mut mesh: Option<Gd<MeshInstance3D>>,
) {
    let k = KEYS.with(Rc::clone);
    let mode = read::<i64>(own, &k.mode);
    let shown = read::<bool>(own, &k.shown);
    let live = if shown { mode } else { THIRD };
    let want = bones(&k, &skeleton, live, read(own, &k.hide_head));
    let was = read::<PackedInt32Array>(own, &k._shrunk);
    // Put back only what this class shrank: a head a critical took off stays off until mend.
    for bone in was.as_slice().iter().filter(|bone| !want.contains(bone)) {
        skeleton.set_bone_pose_scale(*bone, Vector3::ONE);
    }
    for bone in &want {
        skeleton.set_bone_pose_scale(*bone, GONE);
    }
    if was.as_slice() != want.as_slice() {
        write(own, &k._shrunk, PackedInt32Array::from(want.as_slice()));
    }
    cap(&k, own, &skeleton, live);
    shadow(&k, own, &skeleton, &mut mesh, live, &want);
    if let Some(mesh) = &mut mesh {
        if mode != THIRD && !shown {
            mesh.set_cast_shadows_setting(ShadowCastingSetting::SHADOWS_ONLY);
        }
        layers(&k, own, mesh);
    }
}

/// The hidden bones to nothing or, for a step or a solve that poses them, back at full size.
pub(crate) fn scale_hidden(own: &Gd<Object>, skeleton: &mut Gd<Skeleton3D>, gone: bool) {
    let shrunk = KEYS.with(|k| read::<PackedInt32Array>(own, &k._shrunk));
    for bone in shrunk.as_slice() {
        skeleton.set_bone_pose_scale(*bone, if gone { GONE } else { Vector3::ONE });
    }
}

/// The own view of a figure in first person, for the script's setters; the staged figures' close calls [`apply`].
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimOwnView {}

#[godot_api]
impl GSSimOwnView {
    /// Applies `own` (a `GSHumanoidOwnView`) to `skeleton` and the body's `mesh`, which may be null.
    #[func]
    fn apply(
        &self,
        mut own: Gd<Object>,
        skeleton: Gd<Skeleton3D>,
        mesh: Option<Gd<MeshInstance3D>>,
    ) {
        crate::calls::hit("GSSimOwnView.apply");
        apply(&mut own, skeleton, mesh);
    }

    /// Scales the bones `own` hides to nothing (`gone`) or back to full size.
    #[func]
    fn scale_hidden(&self, own: Gd<Object>, mut skeleton: Gd<Skeleton3D>, gone: bool) {
        crate::calls::hit("GSSimOwnView.scale_hidden");
        scale_hidden(&own, &mut skeleton, gone);
    }

    /// Every bone at full size, then what `own` hides.
    #[func]
    pub(crate) fn mend(
        &self,
        mut own: Gd<Object>,
        mut skeleton: Gd<Skeleton3D>,
        mesh: Option<Gd<MeshInstance3D>>,
    ) {
        crate::calls::hit("GSSimOwnView.mend");
        for bone in 0..skeleton.get_bone_count() {
            skeleton.set_bone_pose_scale(bone, Vector3::ONE);
        }
        KEYS.with(|k| write(&mut own, &k._shrunk, PackedInt32Array::new()));
        apply(&mut own, skeleton, mesh);
    }

    /// `GSHumanoidFigure.recolour`: a new paint on the same body swaps the material, another body rebuilds.
    #[func]
    fn recolour(&self, mut figure: Gd<Object>, look: Option<Gd<Object>>) {
        crate::calls::hit("GSSimOwnView.recolour");
        let Some(look) = look else { return };
        KEYS.with(|k| {
            let old = held::<Object>(&figure, &k.look);
            let mesh = held::<MeshInstance3D>(&figure, &k._mesh);
            let same = old.is_some_and(|old| old.get(&k.body) == look.get(&k.body));
            match mesh {
                Some(mut mesh) if same => {
                    figure.set(&k.look, &look.to_variant());
                    figure.call(&k.tell_cap, &[]);
                    let material = figure.call(&k.material_for, &[look.to_variant()]);
                    if let Ok(material) = material.try_to::<Option<Gd<Material>>>() {
                        mesh.set_material_override(material.as_ref());
                    }
                }
                _ => {
                    let height = figure.get(&k.height);
                    figure.call(&k.build, &[look.to_variant(), height]);
                }
            }
        });
    }

    /// Tells the own view the colour of the hips' cap; `assets` is `GSHumanoidAssets`.
    #[func]
    fn tell_cap(&self, figure: Gd<Object>, mut assets: Gd<Object>) {
        crate::calls::hit("GSSimOwnView.tell_cap");
        KEYS.with(|k| {
            if read::<i64>(&figure, &k.first_person) != LEGS {
                return;
            }
            let Some(look) = held::<Object>(&figure, &k.look) else {
                return;
            };
            if let Some(mut own) = held::<Object>(&figure, &k._own) {
                let colour = assets.call(&k.waist_colour, &[look.to_variant()]);
                own.set(&k.cap_colour, &colour);
            }
        });
    }
}
