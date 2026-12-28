//! `GSSimPosedBox`: the world box round a posed skeleton's bones, for a wall probe or a cull that must not
//! use a skinned mesh's bind-pose box. Presentation only: it never feeds the simulation.

use crate::world_hold::{gv, v3, xf};
use godot::classes::{Geometry2D, MeshInstance3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_arms::{Aabb as Box3, merge, near, posed_box, xform_box};
use gs_sim_math::{Vec3 as V3, maxf};

/// Holds nothing: one instance serves every skeleton.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPosedBox;

#[godot_api]
impl GSSimPosedBox {
    /// The box round every bone of `skeleton` as posed now, in world space, grown by `pad` metres. An empty box for no bones.
    #[func]
    fn world_box(&self, skeleton: Gd<Skeleton3D>, pad: f64) -> Aabb {
        crate::calls::hit("GSSimPosedBox.world_box");
        let b = bones_box(&skeleton, pad);
        Aabb::new(gv(b.position), gv(b.size))
    }

    /// One world box round every mesh of `meshes` that has a mesh and is visible in the tree: a skinned one round its
    /// posed bones grown by `pad` metres, any other by its own box. A size of -1 on every axis when none is drawn.
    #[func]
    fn drawn_box(&self, meshes: Array<Gd<MeshInstance3D>>, pad: f64) -> Aabb {
        crate::calls::hit("GSSimPosedBox.drawn_box");
        match whole_box(meshes.iter_shared(), pad) {
            Some(b) => Aabb::new(gv(b.position), gv(b.size)),
            None => Aabb::new(Vector3::ZERO, -Vector3::ONE),
        }
    }

    /// How far along its own back axis `eye` must see the drawn, unskinned meshes of `meshes` slide away so none has a box
    /// point nearer than `keep` metres. Meshes under `skip_under`, and any with the meta `skip_meta` on it or its parent, do not count.
    #[func]
    fn body_slide(
        &self,
        meshes: Array<Gd<MeshInstance3D>>,
        eye: Transform3D,
        keep: f64,
        skip_under: Option<Gd<Node>>,
        skip_meta: StringName,
    ) -> f64 {
        crate::calls::hit("GSSimPosedBox.body_slide");
        slide_off(
            meshes.iter_shared(),
            &xf(eye),
            keep,
            skip_under.as_ref(),
            &skip_meta,
        )
    }

    /// How far a gun pulled to the share `pull` of its distance must slide away so the plane `clear` metres ahead of the eye
    /// (`to_eye`: world to view) cuts none of `meshes`: the pull's own cut, or the whole cut times `fade`, whichever is more.
    #[func]
    fn pulled_cut(
        &self,
        meshes: Array<Gd<MeshInstance3D>>,
        to_eye: Transform3D,
        clear: f64,
        pull: f64,
        fade: f64,
    ) -> f64 {
        crate::calls::hit("GSSimPosedBox.pulled_cut");
        cut_of_pull(meshes.iter_shared(), &xf(to_eye), clear, pull, fade)
    }

    /// How far the drawn meshes of `meshes` reach through the plane `clear` metres ahead of the eye (`to_eye`: world to view),
    /// counting only those it cuts inside `view` (a polygon on that plane; an empty one counts them all). 0 when none does.
    #[func]
    fn cut_depth(
        &self,
        meshes: Array<Gd<MeshInstance3D>>,
        to_eye: Transform3D,
        clear: f64,
        view: PackedVector2Array,
    ) -> f64 {
        crate::calls::hit("GSSimPosedBox.cut_depth");
        deepest_cut(meshes.iter_shared(), &xf(to_eye), clear, &view)
    }
}

/// [`GSSimPosedBox::drawn_box`] of any run of meshes, or `None` when none is drawn.
pub(crate) fn whole_box(
    meshes: impl Iterator<Item = Gd<MeshInstance3D>>,
    pad: f64,
) -> Option<Box3> {
    let mut whole: Option<Box3> = None;
    for mesh in meshes {
        if !drawn(&mesh) {
            continue;
        }
        let skeleton = mesh
            .get_skin()
            .and_then(|_| mesh.try_get_node_as::<Skeleton3D>(&mesh.get_skeleton_path()))
            .filter(|s| s.get_bone_count() > 0);
        let one = match skeleton {
            Some(skeleton) => bones_box(&skeleton, pad),
            None => xform_box(&xf(mesh.get_global_transform()), &own_box(&mesh)),
        };
        whole = Some(whole.map_or(one, |w| merge(&w, &one)));
    }
    whole
}

/// [`GSSimPosedBox::body_slide`] over any run of meshes.
pub(crate) fn slide_off(
    meshes: impl Iterator<Item = Gd<MeshInstance3D>>,
    eye: &gs_sim_math::Xform,
    keep: f64,
    skip_under: Option<&Gd<Node>>,
    skip_meta: &StringName,
) -> f64 {
    let inverse = eye.affine_inverse();
    let mut slide = 0.0;
    for mesh in meshes {
        if !drawn(&mesh) || mesh.get_skin().is_some() {
            continue;
        }
        let to_mesh = xf(mesh.get_global_transform());
        let Some(one) = near::slide_off_eye(eye, &inverse, &to_mesh, &own_box(&mesh), keep) else {
            continue;
        };
        // Asked only of a part that is too near: most never are.
        let skipped = skip_under.is_some_and(|n| n.is_ancestor_of(&mesh))
            || mesh.has_meta(skip_meta)
            || mesh.get_parent().is_some_and(|p| p.has_meta(skip_meta));
        if !skipped {
            slide = maxf(slide, one);
        }
    }
    slide
}

/// [`GSSimPosedBox::pulled_cut`] over any run of meshes.
pub(crate) fn cut_of_pull(
    meshes: impl Iterator<Item = Gd<MeshInstance3D>>,
    to_eye: &gs_sim_math::Xform,
    clear: f64,
    pull: f64,
    fade: f64,
) -> f64 {
    let (mut share, mut whole) = (0.0, 0.0);
    for mesh in meshes.filter(drawn) {
        let nearest = near::nearest(&seen_corners(to_eye, &mesh));
        whole = maxf(whole, clear - nearest);
        share = maxf(share, near::pulled_share(nearest, clear, pull));
    }
    maxf(share, whole * fade)
}

/// [`GSSimPosedBox::cut_depth`]'s sum over any run of meshes.
pub(crate) fn deepest_cut(
    meshes: impl Iterator<Item = Gd<MeshInstance3D>>,
    to_eye: &gs_sim_math::Xform,
    clear: f64,
    view: &PackedVector2Array,
) -> f64 {
    let mut worst = 0.0;
    for mesh in meshes.filter(drawn) {
        let corners = seen_corners(to_eye, &mesh);
        let cut = clear - near::nearest(&corners);
        // A mesh no deeper than the worst cannot change the answer, so its section is never worked out.
        if cut > worst && (view.is_empty() || section_meets(&corners, clear, view)) {
            worst = cut;
        }
    }
    worst
}

fn drawn(mesh: &Gd<MeshInstance3D>) -> bool {
    mesh.get_mesh().is_some() && mesh.is_visible_in_tree()
}

fn own_box(mesh: &Gd<MeshInstance3D>) -> Box3 {
    let own = mesh.get_aabb();
    Box3 {
        position: v3(own.position),
        size: v3(own.size),
    }
}

fn seen_corners(to_eye: &gs_sim_math::Xform, mesh: &Gd<MeshInstance3D>) -> [V3; 8] {
    near::corners(
        &to_eye.mul(&xf(mesh.get_global_transform())),
        &own_box(mesh),
    )
}

/// Whether the box's section on the plane overlaps `view`: the engine's own hull and polygon clip, as the script asks them.
fn section_meets(corners: &[V3; 8], clear: f64, view: &PackedVector2Array) -> bool {
    let cut = near::section(corners, clear);
    if cut.len() < 3 {
        return false;
    }
    let points: PackedVector2Array = cut.iter().map(|&(x, y)| Vector2::new(x, y)).collect();
    let mut geometry = Geometry2D::singleton();
    let mut hull = geometry.convex_hull(&points);
    let last = hull.len().saturating_sub(1);
    if hull.len() > 1 && hull[0] == hull[last] {
        hull.remove(last);
    }
    hull.len() >= 3 && !geometry.intersect_polygons(&hull, view).is_empty()
}

fn bones_box(skeleton: &Gd<Skeleton3D>, pad: f64) -> Box3 {
    let world = xf(skeleton.get_global_transform());
    let bones = (0..skeleton.get_bone_count()).map(|i| v3(skeleton.get_bone_global_pose(i).origin));
    posed_box(&world, bones, pad as f32)
}
