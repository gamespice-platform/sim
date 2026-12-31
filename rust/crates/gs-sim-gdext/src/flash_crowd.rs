//! `GSSimFlashCrowd`: everyone else's flashlight beams. The class owns each beam's switch, place and aim, places the
//! lights and picks the drawn and shadowed ones; the script makes, styles and frees the lights and plays the clicks.

use godot::classes::SpotLight3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::flash::FlashCrowd;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlashCrowd {
    crowd: FlashCrowd,
    /// Each beam's light, in the crowd's order.
    lights: Vec<Gd<SpotLight3D>>,
}

impl GSSimFlashCrowd {
    pub(crate) fn put(&mut self, id: i64, origin: Vector3, direction: Vector3) {
        if let Some((at, (cols, stands))) = self.crowd.place(id, v(origin), v(direction))
            && self.lights[at].is_instance_valid()
        {
            let basis = Basis::from_cols(g(cols[0]), g(cols[1]), g(cols[2]));
            self.lights[at].set_global_transform(Transform3D::new(basis, g(stands)));
        }
    }
}

#[godot_api]
impl GSSimFlashCrowd {
    /// A beam drawn by [param light]; [param origin] counts only when [param placed]. Returns its id, never used again.
    #[func]
    pub(crate) fn add(
        &mut self,
        light: Gd<SpotLight3D>,
        lit: bool,
        placed: bool,
        origin: Vector3,
    ) -> i64 {
        crate::calls::hit("GSSimFlashCrowd.add");
        self.lights.push(light);
        self.crowd.add(lit, placed.then(|| v(origin)))
    }

    /// Forgets beam [param id]; its light is the script's to free.
    #[func]
    pub(crate) fn remove(&mut self, id: i64) {
        crate::calls::hit("GSSimFlashCrowd.remove");
        if let Some(at) = self.crowd.remove(id) {
            self.lights.remove(at);
        }
    }

    #[func]
    pub(crate) fn set_lit(&mut self, id: i64, lit: bool) {
        crate::calls::hit("GSSimFlashCrowd.set_lit");
        self.crowd.set_lit(id, lit);
    }

    /// Places one beam; a still one writes nothing.
    #[func]
    fn place(&mut self, id: i64, origin: Vector3, direction: Vector3) {
        crate::calls::hit("GSSimFlashCrowd.place");
        self.put(id, origin, direction);
    }

    /// Places many beams, one origin and direction per id.
    #[func]
    pub(crate) fn place_many(
        &mut self,
        ids: PackedInt64Array,
        origins: PackedVector3Array,
        directions: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimFlashCrowd.place_many");
        let places = origins.as_slice().iter().zip(directions.as_slice());
        for (id, (origin, direction)) in ids.as_slice().iter().zip(places) {
            self.put(*id, *origin, *direction);
        }
    }

    /// Where beam [param id] was last placed, or [param fallback].
    #[func]
    pub(crate) fn origin_of(&self, id: i64, fallback: Vector3) -> Vector3 {
        crate::calls::hit("GSSimFlashCrowd.origin_of");
        self.crowd.origin(id).map_or(fallback, g)
    }

    /// Shows the nearest [param remote] lit beams within [param range] of [param viewer], the nearest
    /// [param shadows] of them with shadows, and hides the rest. Returns (drawn, shadowed).
    #[func]
    pub(crate) fn rank(
        &mut self,
        viewer: Vector3,
        range: f64,
        remote: i64,
        shadows: i64,
    ) -> Vector2i {
        crate::calls::hit("GSSimFlashCrowd.rank");
        let count = |n: i64| usize::try_from(n).unwrap_or(0);
        let (looks, drawn, shadowed) =
            self.crowd
                .rank(v(viewer), range, count(remote), count(shadows));
        for (light, look) in self.lights.iter_mut().zip(looks) {
            if light.is_instance_valid() {
                light.set_visible(look.drawn);
                light.set_shadow(look.shadow);
            }
        }
        Vector2i::new(drawn as i32, shadowed as i32)
    }
}
