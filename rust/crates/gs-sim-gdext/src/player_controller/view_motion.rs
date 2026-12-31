//! `GSSimFpsViewMotion`: the eased half of gs-player-controller's `GSFpsViewMotion`, whose script holds the tuning.

use crate::killview_roster::names;
use crate::roster_tick::{field, vec3};
use godot::prelude::*;
use gs_sim_present::view_motion::{Motion, Moving, Tuning};

/// Where the controller state's block keeps what is read here.
const VELOCITY: usize = 3;
const YAW: usize = 12;
const SLIDE_TIME: usize = 17;
const WALL_RUN_TIME: usize = 22;
const WALL_NORMAL: usize = 27;
const BLOCK: usize = 30;

names! {
    _f, strafe_roll, strafe_roll_reference, strafe_roll_response, slide_roll, wall_run_roll, wall_run_roll_response,
    wall_run_eye_shift, wall_run_body_roll, wall_run_body_yaw, wall_run_body_response, roll_limit, landing_dip,
    landing_reference_speed, landing_min_speed, landing_recovery, landing_pitch, landing_strength, fov_speed_gain,
    fov_speed_floor, fov_speed_reference, fov_response, slide_fov_gain, wall_run_fov_gain,
}

fn tuning_of(of: &Gd<Object>, k: &Names) -> Tuning {
    let read = |name: &StringName| field::<f64>(of, name).unwrap_or(0.0) as f32;
    Tuning {
        strafe_roll: read(&k.strafe_roll),
        strafe_roll_reference: read(&k.strafe_roll_reference),
        strafe_roll_response: read(&k.strafe_roll_response),
        slide_roll: read(&k.slide_roll),
        wall_run_roll: read(&k.wall_run_roll),
        wall_run_roll_response: read(&k.wall_run_roll_response),
        wall_run_eye_shift: read(&k.wall_run_eye_shift),
        wall_run_body_roll: read(&k.wall_run_body_roll),
        wall_run_body_yaw: read(&k.wall_run_body_yaw),
        wall_run_body_response: read(&k.wall_run_body_response),
        roll_limit: read(&k.roll_limit),
        landing_dip: read(&k.landing_dip),
        landing_reference_speed: read(&k.landing_reference_speed),
        landing_min_speed: read(&k.landing_min_speed),
        landing_recovery: read(&k.landing_recovery),
        landing_pitch: read(&k.landing_pitch),
        landing_strength: read(&k.landing_strength),
        fov_speed_gain: read(&k.fov_speed_gain),
        fov_speed_floor: read(&k.fov_speed_floor),
        fov_speed_reference: read(&k.fov_speed_reference),
        fov_response: read(&k.fov_response),
        slide_fov_gain: read(&k.slide_fov_gain),
        wall_run_fov_gain: read(&k.wall_run_fov_gain),
    }
}

fn xyz(at: Vector3) -> [f32; 3] {
    [at.x, at.y, at.z]
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFpsViewMotion {
    pub(crate) motion: Motion,
    /// As last read from the script that owns this.
    pub(crate) tuning: Tuning,
    #[init(val = Names::new())]
    names: Names,
}

impl GSSimFpsViewMotion {
    /// Eases everything toward the controller state block `f`, as `tuned` is set.
    pub(crate) fn ease(&mut self, tuned: &Gd<Object>, f: &[f64], delta: f64) {
        if f.len() < BLOCK {
            return;
        }
        self.tuning = tuning_of(tuned, &self.names);
        let moving = Moving {
            velocity: xyz(vec3(f, VELOCITY)),
            wall_normal: xyz(vec3(f, WALL_NORMAL)),
            yaw_deg: f[YAW] as f32,
            sliding: f[SLIDE_TIME] >= 0.0,
            wall_running: f[WALL_RUN_TIME] >= 0.0,
        };
        self.motion.advance(&self.tuning, &moving, delta as f32);
    }
}

#[godot_api]
impl GSSimFpsViewMotion {
    /// Eases everything [param delta] seconds toward [param state], as [param tuned] (the script object) is set.
    #[func]
    pub(crate) fn advance(&mut self, tuned: Gd<Object>, state: Option<Gd<Object>>, delta: f64) {
        crate::calls::hit("GSSimFpsViewMotion.advance");
        let Some(block) = state.and_then(|s| field::<PackedFloat64Array>(&s, &self.names._f))
        else {
            return;
        };
        self.ease(&tuned, block.as_slice(), delta);
    }

    /// Kicks the landing dip for a touchdown at [param impact] metres a second.
    #[func]
    pub(crate) fn note_landing(&mut self, tuned: Gd<Object>, impact: f64) {
        crate::calls::hit("GSSimFpsViewMotion.note_landing");
        self.tuning = tuning_of(&tuned, &self.names);
        self.motion.note_landing(&self.tuning, impact as f32);
    }

    /// Everything back to rest at once.
    #[func]
    fn snap(&mut self) {
        crate::calls::hit("GSSimFpsViewMotion.snap");
        self.motion = Motion::default();
    }

    #[func]
    fn roll(&self, limit: f64) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.roll");
        f64::from(self.motion.roll(limit as f32))
    }

    #[func]
    fn strafe_roll(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.strafe_roll");
        f64::from(self.motion.strafe)
    }

    #[func]
    fn wall_roll(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.wall_roll");
        f64::from(self.motion.wall_roll)
    }

    #[func]
    fn body_roll(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.body_roll");
        f64::from(self.motion.body_roll)
    }

    #[func]
    fn body_yaw(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.body_yaw");
        f64::from(self.motion.body_yaw)
    }

    #[func]
    fn eye_shift(&self) -> Vector3 {
        crate::calls::hit("GSSimFpsViewMotion.eye_shift");
        Vector3::from_array(self.motion.eye_shift)
    }

    #[func]
    fn eye_drop(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.eye_drop");
        f64::from(self.motion.dip)
    }

    #[func]
    fn pitch(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.pitch");
        f64::from(self.motion.pitch(&self.tuning))
    }

    #[func]
    fn fov_added(&self) -> f64 {
        crate::calls::hit("GSSimFpsViewMotion.fov_added");
        f64::from(self.motion.fov)
    }
}

pub(crate) fn body_angles(motion: &mut Gd<Object>) -> (f64, f64) {
    static MOTION: crate::stock::Stock =
        crate::stock::Stock::new("gs_fps_view_motion.gd", &["body_yaw", "body_roll"]);
    if MOTION.extends(motion)
        && MOTION.own(motion) == 0
        && let Ok(native) = motion.get("native").try_to::<Gd<GSSimFpsViewMotion>>()
    {
        let native = native.bind();
        return (native.body_yaw(), native.body_roll());
    }
    (
        motion.call("body_yaw", &[]).try_to().unwrap_or_default(),
        motion.call("body_roll", &[]).try_to().unwrap_or_default(),
    )
}

/// The camera's roll, pitch, dip and widening after advancing the rendered state.
pub(crate) fn camera(
    mut motion: Gd<Object>,
    state: Gd<Object>,
    delta: f64,
    snap: bool,
) -> (Vector3, f64) {
    static MOTION: crate::stock::Stock = crate::stock::Stock::new(
        "gs_fps_view_motion.gd",
        &["snap", "advance", "roll", "pitch", "eye_drop", "fov_added"],
    );
    if MOTION.extends(&motion)
        && MOTION.own(&motion) == 0
        && let Ok(mut native) = motion.get("native").try_to::<Gd<GSSimFpsViewMotion>>()
    {
        let mut native = native.bind_mut();
        if snap {
            native.snap();
            return (Vector3::ZERO, 0.0);
        }
        let limit = motion.get("roll_limit").to::<f64>();
        native.advance(motion, Some(state), delta);
        return (
            Vector3::new(
                native.roll(limit).to_radians() as f32,
                native.pitch().to_radians() as f32,
                native.eye_drop() as f32,
            ),
            native.fov_added(),
        );
    }
    if snap {
        motion.call("snap", &[]);
        return (Vector3::ZERO, 0.0);
    }
    motion.call("advance", &vslice![state, delta]);
    let mut ask = |name: &str| motion.call(name, &[]).to::<f64>();
    (
        Vector3::new(
            ask("roll").to_radians() as f32,
            ask("pitch").to_radians() as f32,
            ask("eye_drop") as f32,
        ),
        ask("fov_added"),
    )
}
