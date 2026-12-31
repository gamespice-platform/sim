//! `GSSimRoofMask`: the bake of the height map GameSpice FX's weather shader tests its flakes against
//! (`gs_sim_weather::Roof`). One call a physics tick casts the rays for as long as its budget allows and,
//! when the last cell is done, hands the material its texture. There is no script twin.

use std::time::Instant;

use godot::classes::image::Format;
use godot::classes::{
    CharacterBody3D, Image, ImageTexture, Object, PhysicsDirectSpaceState3D,
    PhysicsRayQueryParameters3D, RigidBody3D, ShaderMaterial,
};
use godot::prelude::*;
use gs_sim_weather::{CELLS, OPEN, Roof};

/// Moving bodies a ray goes on through before a cell counts as open.
const SKIPS: usize = 4;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoofMask {
    #[init(val = Roof::new(0.5))]
    roof: Roof,
    #[init(val = 1)]
    layers: u32,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
    texture: Option<Gd<ImageTexture>>,
    rays: i64,
    ticks: i64,
    usec: i64,
    worst: i64,
}

impl GSSimRoofMask {
    /// The height of the highest static surface under `from`, down to `to`.
    fn cast(
        query: &mut Gd<PhysicsRayQueryParameters3D>,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        from: Vector3,
        to: Vector3,
    ) -> f32 {
        query.set_from(from);
        query.set_to(to);
        let mut skip = Array::<Rid>::new();
        let mut height = OPEN;
        for _ in 0..SKIPS {
            let hit = space.intersect_ray(&*query);
            if hit.is_empty() {
                break;
            }
            let body = hit
                .get("collider")
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            let moving = body.is_some_and(|b| {
                b.clone().try_cast::<CharacterBody3D>().is_ok()
                    || b.try_cast::<RigidBody3D>().is_ok()
            });
            if !moving {
                height = hit.get("position").map_or(OPEN, |v| v.to::<Vector3>().y);
                break;
            }
            let Some(rid) = hit.get("rid") else { break };
            skip.push(rid.to::<Rid>());
            query.set_exclude(&skip);
        }
        if !skip.is_empty() {
            query.set_exclude(&Array::<Rid>::new());
        }
        height
    }

    fn give(&mut self, material: &mut Gd<ShaderMaterial>) {
        let Some(image) = self.image() else { return };
        match &mut self.texture {
            Some(texture) => texture.update(&image),
            None => self.texture = ImageTexture::create_from_image(&image),
        }
        let (x, z) = self.roof.origin();
        material.set_shader_parameter("roof_map", &self.texture.to_variant());
        material.set_shader_parameter("roof_origin", &Vector2::new(x, z).to_variant());
        material.set_shader_parameter("roof_size", &self.roof.span().to_variant());
    }
}

#[godot_api]
impl GSSimRoofMask {
    /// Starts over with cells `cell` metres wide, where bodies on the physics `layers` are roofs.
    #[func]
    pub(crate) fn setup(&mut self, cell: f32, layers: i64) {
        crate::calls::hit("GSSimRoofMask.setup");
        self.roof = Roof::new(cell);
        self.layers = layers as u32;
        self.query = None;
    }

    /// Whether a new bake is due for a camera at `viewer`.
    #[func]
    pub(crate) fn stale(&self, viewer: Vector3) -> bool {
        crate::calls::hit("GSSimRoofMask.stale");
        self.roof.stale(viewer.x, viewer.z)
    }

    /// Moves the window to `viewer` and queues the cells the last bake does not cover.
    #[func]
    pub(crate) fn start(&mut self, viewer: Vector3) {
        crate::calls::hit("GSSimRoofMask.start");
        self.roof.start(viewer.x, viewer.y, viewer.z);
        (self.rays, self.ticks, self.usec, self.worst) = (0, 0, 0, 0);
    }

    /// Whether rays are still to be cast.
    #[func]
    fn baking(&self) -> bool {
        crate::calls::hit("GSSimRoofMask.baking");
        self.roof.baking()
    }

    /// Casts queued rays in `space` for up to `budget_usec` (0: all of them), at least one. True once
    /// none is left, when `material`, if given, has been told the new map.
    #[func]
    pub(crate) fn step(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        budget_usec: i64,
        material: Option<Gd<ShaderMaterial>>,
    ) -> bool {
        crate::calls::hit("GSSimRoofMask.step");
        let began = Instant::now();
        let layers = self.layers;
        let query = self.query.get_or_insert_with(|| {
            let mut q = PhysicsRayQueryParameters3D::new_gd();
            q.set_collision_mask(layers);
            q
        });
        while let Some((x, top, z, bottom)) = self.roof.ray() {
            let height = Self::cast(
                query,
                &mut space,
                Vector3::new(x, top, z),
                Vector3::new(x, bottom, z),
            );
            self.roof.put(height);
            self.rays += 1;
            if budget_usec > 0 && began.elapsed().as_micros() >= budget_usec as u128 {
                break;
            }
        }
        let done = !self.roof.baking();
        if done && let Some(mut material) = material {
            self.give(&mut material);
        }
        let took = began.elapsed().as_micros() as i64;
        self.ticks += 1;
        self.usec += took;
        self.worst = self.worst.max(took);
        done
    }

    /// The height at world `x`, `z`; -1e9 where there is nothing or outside the window.
    #[func]
    fn height_at(&self, x: f32, z: f32) -> f32 {
        crate::calls::hit("GSSimRoofMask.height_at");
        self.roof.height_at(x, z)
    }

    /// The window's side in metres.
    #[func]
    fn span(&self) -> f32 {
        crate::calls::hit("GSSimRoofMask.span");
        self.roof.span()
    }

    /// The world x and z of the window's low corner.
    #[func]
    fn origin(&self) -> Vector2 {
        crate::calls::hit("GSSimRoofMask.origin");
        let (x, z) = self.roof.origin();
        Vector2::new(x, z)
    }

    /// The map as a one-channel float image; null before the first bake.
    #[func]
    fn image(&self) -> Option<Gd<Image>> {
        crate::calls::hit("GSSimRoofMask.image");
        let heights = self.roof.heights();
        if heights.is_empty() {
            return None;
        }
        let mut bytes = Vec::with_capacity(heights.len() * 4);
        for h in heights {
            bytes.extend_from_slice(&h.to_le_bytes());
        }
        Image::create_from_data(
            CELLS,
            CELLS,
            false,
            Format::RF,
            &PackedByteArray::from(bytes),
        )
    }

    /// What the last bake cost so far: {rays, ticks, usec, worst_usec}.
    #[func]
    fn cost(&self) -> VarDictionary {
        crate::calls::hit("GSSimRoofMask.cost");
        vdict! {
            "rays" => self.rays,
            "ticks" => self.ticks,
            "usec" => self.usec,
            "worst_usec" => self.worst,
        }
    }
}
