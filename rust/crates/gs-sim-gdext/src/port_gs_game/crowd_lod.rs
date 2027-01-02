//! `GSSimCrowdLod`: the base class of `GSGameCrowdLod`. It keeps where the camera is and what it sees, and judges a
//! whole crowd from that. The presets, the settings key and the console variable stay in the script, whose `near`,
//! `far`, `shadow_until` and `enabled` are read here.
// scripts read these properties by their underscore names
#![allow(non_snake_case)]
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::Camera3D;
use godot::prelude::*;
use gs_sim_math::Vec3 as V3;
use gs_sim_present::{Config, Plane as P, classify};

/// Past every map: the tier is pushed out of reach.
const NEVER: f64 = 1.0e30;

/// The frame's camera and the crowd's judge. `zz/views.rs` writes the same members for its own batch.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCrowdLod {
    /// Where the camera is; `Vector3.INF` when nothing judges.
    #[var]
    #[init(val = Vector3::INF)]
    camera_at: Vector3,
    #[var]
    _planes: Array<Plane>,
    #[var]
    #[init(val = Vector3::FORWARD)]
    _forward: Vector3,
    /// The last [method settings].
    #[var]
    _settings: PackedFloat64Array,
    base: Base<RefCounted>,
}

fn v3(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}

#[godot_api]
impl GSSimCrowdLod {
    /// Where the camera is and what it sees this frame. Null (or `cl_crowd_lod 0`) keeps every member in view.
    #[func]
    fn refresh(&mut self, camera: Option<Gd<Camera3D>>) {
        crate::calls::hit("GSSimCrowdLod.refresh");
        let on = self.base().get("enabled").booleanize();
        self._planes.clear();
        let Some(camera) = camera.filter(|camera| on && camera.is_inside_tree()) else {
            self.camera_at = Vector3::INF;
            return;
        };
        self.camera_at = camera.get_global_position();
        self._forward = -camera.get_global_transform().basis.col_c();
        self._planes.extend_array(&camera.get_frustum());
    }

    /// Whether there is a camera to judge from (see [method refresh]). Without one every code is 0: every frame,
    /// with a shadow.
    #[func]
    fn judges(&self) -> bool {
        crate::calls::hit("GSSimCrowdLod.judges");
        self.sees()
    }

    /// The ten settings `GSSimPresentLod.classify` takes, from the script's ranges.
    #[func]
    fn settings(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimCrowdLod.settings");
        let c = self.ranges();
        self._settings = PackedFloat64Array::from([
            c.near2,
            c.cone,
            c.radius,
            c.farthest2,
            c.far2,
            c.anim_far2,
            c.anim_near2,
            c.figure2,
            f64::from(u8::from(c.frustum_on)),
            f64::from(u8::from(c.occlusion)),
        ]);
        self._settings.clone()
    }

    /// One code per position of [param ats]: the tier (unseen, else the clip rate by distance) and the bit past the
    /// shadow range. All zero when nothing judges ([method judges]).
    #[func]
    fn classify(&self, ats: PackedVector3Array) -> PackedInt32Array {
        crate::calls::hit("GSSimCrowdLod.classify");
        if !self.sees() {
            return PackedInt32Array::from(vec![0; ats.len()]);
        }
        let flat: Vec<f32> = ats
            .as_slice()
            .iter()
            .flat_map(|at| [at.x, at.y, at.z])
            .collect();
        let planes: Vec<P> = self
            ._planes
            .iter_shared()
            .map(|p| P {
                normal: v3(p.normal),
                d: p.d,
            })
            .collect();
        let mut codes = Vec::new();
        classify(
            &self.ranges(),
            &flat,
            v3(self.camera_at),
            v3(self._forward),
            &planes,
            &mut codes,
        );
        PackedInt32Array::from(codes)
    }
}

impl GSSimCrowdLod {
    fn sees(&self) -> bool {
        self.camera_at != Vector3::INF && !self._planes.is_empty()
    }

    /// near2 is below zero so every body is frustum-tested; the anim tiers are out of reach.
    fn ranges(&self) -> Config {
        let square = |name: &str| {
            self.base()
                .get(name)
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
                .powi(2)
        };
        Config {
            near2: -1.0,
            cone: 0.0,
            radius: 1.5,
            farthest2: square("far"),
            far2: square("near"),
            anim_far2: NEVER,
            anim_near2: NEVER,
            figure2: square("shadow_until"),
            frustum_on: true,
            occlusion: false,
        }
    }
}
