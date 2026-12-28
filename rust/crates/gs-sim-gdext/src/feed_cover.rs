//! `GSSimFeedCover`: a belt gun's feed cover taken off its seat for a reload and put back (fc-weapons'
//! `aw_feed_cover.gd`). Off its seat the cover is a node of its own and the body (and the stock split off it) are copies
//! without it; seated, the gun draws exactly the meshes it came with.

use crate::names::held;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, BaseMaterial3D, Material, Mesh, MeshInstance3D, Node, Node3D};
use godot::prelude::*;

const NODE_NAME: &str = "feed_cover";
/// The stock split off a body mesh (`aw_ads_stock.gd`).
const STOCK: &str = "ads_stock";
const SEATED: &str = "aw_cover_seated";
/// The optic's mount, and where it stands with the cover shut: the optic is bolted to the cover and goes up with it.
const OPTIC: &str = "socket_optic";
const OPTIC_REST: &str = "aw_optic_rest";
/// On a source mesh: its copies without a cover, by cover material.
const CUTS: &str = "aw_cover_cuts";

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFeedCover {}

#[godot_api]
impl GSSimFeedCover {
    /// [method lift] with the gun and the cover row a view model holds (`_weapon`, `_art.reload.cover`).
    #[func]
    fn lift_of(view: Gd<Object>) {
        crate::calls::hit("GSSimFeedCover.lift_of");
        let (Some(weapon), Some(art)) = (
            held::<Node3D>(&view, &StringName::from("_weapon")),
            held::<Object>(&view, &StringName::from("_art")),
        ) else {
            return;
        };
        let cover = art
            .get("reload")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|reload| reload.get("cover"))
            .and_then(|row| row.try_to::<VarDictionary>().ok());
        if let Some(row) = cover {
            lift_cover(&weapon, &row);
        }
    }

    /// [method seat] on the gun a view model holds.
    #[func]
    fn seat_of(view: Gd<Object>) {
        crate::calls::hit("GSSimFeedCover.seat_of");
        if let Some(weapon) = held::<Node3D>(&view, &StringName::from("_weapon")) {
            seat_cover(&weapon);
        }
    }

    /// Takes the cover of `weapon` off its seat, a node of its own named by `row` (`material`): the library swings it about
    /// the row's `hinge` and carries the optic from the place kept here.
    #[func]
    fn lift(weapon: Option<Gd<Node3D>>, row: VarDictionary) {
        crate::calls::hit("GSSimFeedCover.lift");
        if let Some(weapon) = weapon {
            lift_cover(&weapon, &row);
        }
    }

    /// Puts the cover of `weapon` back: the node hidden, the body and stock their own meshes again, the optic where it was.
    #[func]
    fn seat(weapon: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimFeedCover.seat");
        if let Some(weapon) = weapon {
            seat_cover(&weapon);
        }
    }

    /// The angle in degrees the cover of `weapon` stands open at (0 seated).
    #[func]
    fn opened(weapon: Option<Gd<Node3D>>) -> f64 {
        crate::calls::hit("GSSimFeedCover.opened");
        let made = weapon.and_then(|w| child::<MeshInstance3D>(&w, NODE_NAME));
        match made {
            Some(made) if made.is_visible() => {
                let turn = made.get_transform().basis.get_quaternion();
                f64::from(2.0 * turn.w.clamp(-1.0, 1.0).acos()).to_degrees()
            }
            _ => 0.0,
        }
    }
}

fn child<T: GodotClass + Inherits<Node>>(under: &Gd<Node3D>, name: &str) -> Option<Gd<T>> {
    under
        .find_child_ex(name)
        .recursive(true)
        .owned(false)
        .done()?
        .try_cast::<T>()
        .ok()
}

fn lift_cover(weapon: &Gd<Node3D>, row: &VarDictionary) {
    if row.is_empty() {
        return;
    }
    let material = row
        .get("material")
        .map(|m| m.stringify().to_string())
        .unwrap_or_default();
    let Some(mut made) =
        child::<MeshInstance3D>(weapon, NODE_NAME).or_else(|| make(weapon, &material))
    else {
        return;
    };
    if !made.is_visible() {
        made.set_visible(true);
        if let Some(body) = made
            .get_parent()
            .and_then(|p| p.try_cast::<MeshInstance3D>().ok())
        {
            unseat(body, &material);
        }
    }
    if let Some(mut socket) = child::<Node3D>(weapon, OPTIC)
        && !socket.has_meta(OPTIC_REST)
    {
        let rest = socket.get_transform();
        socket.set_meta(OPTIC_REST, &rest.to_variant());
    }
}

fn seat_cover(weapon: &Gd<Node3D>) {
    let Some(mut made) = child::<MeshInstance3D>(weapon, NODE_NAME) else {
        return;
    };
    if !made.is_visible() {
        return;
    }
    made.set_visible(false);
    if let Some(mut socket) = child::<Node3D>(weapon, OPTIC)
        && socket.has_meta(OPTIC_REST)
        && let Ok(rest) = socket.get_meta(OPTIC_REST).try_to::<Transform3D>()
    {
        socket.set_transform(rest);
    }
    if let Some(body) = made
        .get_parent()
        .and_then(|p| p.try_cast::<MeshInstance3D>().ok())
    {
        for mut part in parts(body) {
            if part.has_meta(SEATED) {
                if let Ok(mesh) = part.get_meta(SEATED).try_to::<Gd<Mesh>>() {
                    part.set_mesh(&mesh);
                }
                part.remove_meta(SEATED);
            }
        }
    }
}

/// The body and the stock split off it.
fn parts(body: Gd<MeshInstance3D>) -> Vec<Gd<MeshInstance3D>> {
    let stock = body
        .get_node_or_null(STOCK)
        .and_then(|n| n.try_cast::<MeshInstance3D>().ok());
    std::iter::once(body).chain(stock).collect()
}

fn surface(mesh: &Gd<Mesh>, material: &str) -> Option<i32> {
    if material.is_empty() {
        return None;
    }
    (0..mesh.get_surface_count()).find(|s| {
        mesh.surface_get_material(*s)
            .is_some_and(|own| own.get_name().to_string() == material)
    })
}

/// The cover of the first body mesh under `weapon` with a surface of `material`, hidden.
fn make(weapon: &Gd<Node3D>, material: &str) -> Option<Gd<MeshInstance3D>> {
    let found = weapon
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .recursive(true)
        .owned(false)
        .done();
    for node in found.iter_shared() {
        let Ok(mut body) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(mesh) = body.get_mesh() else {
            continue;
        };
        let Some(s) = surface(&mesh, material) else {
            continue;
        };
        if body.get_name().to_string() == STOCK {
            continue;
        }
        let stock = body
            .get_node_or_null(STOCK)
            .and_then(|n| n.try_cast::<MeshInstance3D>().ok())
            .and_then(|n| n.get_mesh());
        let lid = lid(std::iter::once(mesh).chain(stock), material);
        let mut made = MeshInstance3D::new_alloc();
        made.set_name(NODE_NAME);
        made.set_mesh(&lid);
        made.set_layer_mask(body.get_layer_mask());
        made.set_cast_shadows_setting(body.get_cast_shadows_setting());
        made.set_visible(false);
        made.set_material_override(body.get_material_override().as_ref());
        let drawn: Option<Gd<Material>> = body.get_active_material(s);
        // The lid is a shell: open, its underside faces the eye.
        let both = drawn
            .clone()
            .and_then(|d| d.try_cast::<BaseMaterial3D>().ok())
            .and_then(|mut d| d.call("duplicate", &[]).try_to::<Gd<BaseMaterial3D>>().ok())
            .map(|mut both| {
                both.set("cull_mode", &2.to_variant()); // BaseMaterial3D.CULL_DISABLED
                both.upcast::<Material>()
            });
        for i in 0..lid.get_surface_count() {
            made.set_surface_override_material(i, both.as_ref().or(drawn.as_ref()));
        }
        body.add_child(&made);
        return Some(made);
    }
    None
}

/// The surfaces of `meshes` drawn with `material`, alone.
fn lid(meshes: impl Iterator<Item = Gd<Mesh>>, material: &str) -> Gd<ArrayMesh> {
    let mut out = ArrayMesh::new_gd();
    for mesh in meshes {
        if let Some(s) = surface(&mesh, material) {
            out.add_surface_from_arrays(PrimitiveType::TRIANGLES, &mesh.surface_get_arrays(s));
        }
    }
    out
}

fn unseat(body: Gd<MeshInstance3D>, material: &str) {
    for mut part in parts(body) {
        if let Some(mesh) = part.get_mesh() {
            part.set_meta(SEATED, &mesh.to_variant());
            part.set_mesh(&without(mesh, material));
        }
    }
}

/// `mesh` with the surface of `material` emptied, kept on the source mesh.
fn without(mut mesh: Gd<Mesh>, material: &str) -> Gd<Mesh> {
    let Some(gone) = surface(&mesh, material) else {
        return mesh;
    };
    let mut cuts = if mesh.has_meta(CUTS) {
        mesh.get_meta(CUTS)
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    } else {
        VarDictionary::new()
    };
    if let Some(kept) = cuts.get(material).and_then(|v| v.try_to::<Gd<Mesh>>().ok()) {
        return kept;
    }
    let mut out = ArrayMesh::new_gd();
    let index_at = ArrayType::INDEX.ord() as usize;
    for s in 0..mesh.get_surface_count() {
        let arrays = mesh.surface_get_arrays(s);
        let mut index = PackedInt32Array::new();
        if s != gone {
            index = arrays
                .get(index_at)
                .and_then(|v| v.try_to::<PackedInt32Array>().ok())
                .unwrap_or_default();
            // A surface drawn without indices is its vertices in order.
            if index.is_empty() {
                let many = arrays
                    .get(ArrayType::VERTEX.ord() as usize)
                    .and_then(|v| v.try_to::<PackedVector3Array>().ok())
                    .map_or(0, |v| v.len());
                index = (0..many as i32).collect::<Vec<i32>>().into();
            }
        }
        // A surface with no triangle here keeps its place with one degenerate triangle, so the instance's surface
        // overrides still line up.
        if index.is_empty() {
            index = PackedInt32Array::from(&[0, 0, 0][..]);
        }
        let mut own = arrays.duplicate_shallow();
        own.set(index_at, &index.to_variant());
        out.add_surface_from_arrays(PrimitiveType::TRIANGLES, &own);
        if let Some(paint) = mesh.surface_get_material(s) {
            let last = out.get_surface_count() - 1;
            out.surface_set_material(last, &paint);
        }
    }
    let out = out.upcast::<Mesh>();
    cuts.set(material, &out.to_variant());
    mesh.set_meta(CUTS, &cuts.to_variant());
    out
}
