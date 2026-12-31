//! The bolt of the strike that is flashing: its mesh is built once a strike, after that only its alpha changes.

use godot::classes::base_material_3d::{BlendMode, CullMode, Flags, ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{
    ArrayMesh, BaseMaterial3D, DisplayServer, MeshInstance3D, StandardMaterial3D,
};
use godot::obj::NewAlloc;
use godot::prelude::*;
use gs_sim_weather::{Storm, bolt_points, bolt_ribbon, distance};

use super::{Frame, GSSimWeather, point, vector};
use crate::names::{held, read, write};

/// `GSWeather.Quality.HIGH`, the first that draws bolts.
const HIGH: i64 = 2;

impl GSSimWeather {
    pub(super) fn bolt(&self, frame: &mut Frame, storm: &Storm, slot: i64, level: f64) {
        let k = &self.k;
        let quality: i64 = frame.config.as_ref().map_or(0, |c| read(c, &k.quality));
        if !read::<bool>(&frame.doc, &k.bolt) || quality < HIGH || slot < 0 {
            return;
        }
        let standing = held::<MeshInstance3D>(&frame.node, &k._bolt);
        let Some(mut bolt) = standing.or_else(|| self.new_bolt(&mut frame.node)) else {
            return;
        };
        let material = bolt.get_material_override();
        if let Some(mut m) = material.and_then(|m| m.try_cast::<BaseMaterial3D>().ok()) {
            let mut colour = m.get_albedo();
            colour.a = (level * 1.4).clamp(0.0, 1.0) as f32;
            m.set_albedo(colour);
        }
        if read::<i64>(&frame.node, &k._bolt_slot) != slot {
            write(&mut frame.node, &k._bolt_slot, slot);
            let ground = vector(storm.position(slot));
            let top = ground + Vector3::UP * storm.height as f32;
            let metres = distance(point(frame.camera), point(ground));
            let lines = self.lines(&frame.doc, slot, top, ground);
            bolt.set_mesh(&mesh(&lines, frame.camera, 0.25 + metres * 0.006));
        }
        bolt.set_visible(true);
    }

    /// The node a weather's bolts are drawn with; `None` where nothing can be drawn.
    fn new_bolt(&self, node: &mut Gd<Node3D>) -> Option<Gd<MeshInstance3D>> {
        if DisplayServer::singleton().get_name() == "headless" {
            return None;
        }
        let mut material = StandardMaterial3D::new_gd();
        material.set_shading_mode(ShadingMode::UNSHADED);
        material.set_transparency(Transparency::ALPHA);
        material.set_blend_mode(BlendMode::ADD);
        material.set_cull_mode(CullMode::DISABLED);
        material.set_flag(Flags::DISABLE_FOG, true);
        material.set_albedo(Color::from_rgb(0.85, 0.9, 1.0));
        let mut bolt = MeshInstance3D::new_alloc();
        bolt.set_as_top_level(true);
        bolt.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        bolt.set_material_override(&material);
        write(node, &self.k._bolt, bolt.clone());
        node.add_child(&bolt);
        Some(bolt)
    }

    /// The points of strike `slot`: the document's stream for "bolt" and that slot.
    pub(super) fn lines(
        &self,
        doc: &Gd<Object>,
        slot: i64,
        top: Vector3,
        bottom: Vector3,
    ) -> [Vec<[f32; 3]>; 3] {
        let named = crate::random::child(self.key(doc) as u64, "bolt");
        let key = crate::random::mix(named ^ crate::random::mix(slot as u64));
        bolt_points(key as i64, point(top), point(bottom))
    }
}

pub(super) fn mesh(lines: &[Vec<[f32; 3]>], viewer: Vector3, width: f64) -> Gd<ArrayMesh> {
    let (vertices, indices) = bolt_ribbon(lines, point(viewer), width);
    let mut mesh = ArrayMesh::new_gd();
    if vertices.len() < 4 {
        return mesh;
    }
    let vertices: PackedVector3Array = vertices.into_iter().map(vector).collect();
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
    arrays.set(
        ArrayType::INDEX.ord() as usize,
        &PackedInt32Array::from(indices).to_variant(),
    );
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}
