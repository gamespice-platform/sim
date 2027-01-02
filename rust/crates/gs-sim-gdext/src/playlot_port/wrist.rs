//! `GSSimPlaylotWrist`: the multi-tool as it is worn, each drawn frame. The raise, the kick, the sway, the hologram's
//! place, and the band's fit to the solved forearm. `playlot_multi_device.gd` builds the parts and paints them.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{Camera3D, Marker3D, MeshInstance3D, Node3D, Skeleton3D, StandardMaterial3D};
use godot::prelude::*;

use super::effects::{burst, facing};
use crate::gs_core::view_lens::{lens_scale, place};
use crate::names::{alive, held, names, read, read_array, write};

names!(Keys {
    _arm,
    _arms,
    _camera,
    _detail_on,
    _effects,
    _glow_material,
    _hands,
    _hold,
    _hold_at,
    _hold_ring,
    _holo,
    _muzzle,
    _palm_glow,
    _screen_material,
    _wear,
    first_person,
    hands_fov,
    lens_neutral,
    on_arms,
    shown,
    skeleton,
});

/// Where an arm is and how it is turned (degrees).
struct Pose {
    at: Vector3,
    turned: Vector3,
}

/// The first-person arm at rest, and raised to read the wrist like a watch. Under the camera, metres.
const FP_LOW: Pose = Pose {
    at: Vector3::new(0.2, -0.24, -0.42),
    turned: Vector3::new(-6.0, 10.0, -8.0),
};
const FP_UP: Pose = Pose {
    at: Vector3::new(0.03, -0.12, -0.36),
    turned: Vector3::new(28.0, -48.0, -22.0),
};
/// The anchor the avatar's hand reaches for, at rest and raised palm-in to read the band. Rest is the seat the zee
/// guns use.
const ARMS_LOW: Pose = Pose {
    at: Vector3::new(0.16, -0.2, -0.36),
    turned: Vector3::new(4.0, 6.0, -4.0),
};
const ARMS_UP: Pose = Pose {
    at: Vector3::new(0.05, -0.15, -0.31),
    turned: Vector3::new(24.0, 40.0, 58.0),
};
const RAISE_SPEED: f64 = 9.0;
/// The band's radius over the forearm's length, and how far back from the wrist joint its centre sits (same unit):
/// both follow the avatar's own arm, so a long thin arm and a short chibi one wear it alike.
const WRIST_FIT: f32 = 0.14;
const WRIST_BACK: f32 = 0.22;
const BAND_RADIUS: f32 = 0.05;
/// The palm emitter, in the real hand's frame (life-size metres: +Y to the fingers, +Z out of the palm).
const PALM_AT: Vector3 = Vector3::new(0.0, 0.045, 0.024);
/// Where the first-person hologram settles, in camera space: right of the crosshair and a little low.
const HOLO_VIEW: Vector3 = Vector3::new(0.17, -0.05, -0.5);
const HOLO_ON_BAND: Vector3 = Vector3::new(0.0, BAND_RADIUS + 0.16, -0.02);
/// Seconds the hold ring outlasts the last held frame.
const HOLD_LINGER: f64 = 0.12;

/// The built device's nodes.
struct Parts {
    device: Gd<Node3D>,
    camera: Option<Gd<Camera3D>>,
    arm: Gd<Node3D>,
    wear: Gd<Node3D>,
    holo: Gd<Node3D>,
    muzzle: Gd<Marker3D>,
    palm_glow: Option<Gd<MeshInstance3D>>,
    effects: Gd<Node3D>,
    glow: Gd<StandardMaterial3D>,
    screen: Option<Gd<StandardMaterial3D>>,
    first_person: bool,
    on_arms: bool,
}

impl Parts {
    fn of(k: &Keys, device: Gd<Node3D>) -> Option<Self> {
        Some(Self {
            camera: alive(&device, &k._camera),
            arm: alive(&device, &k._arm)?,
            wear: alive(&device, &k._wear)?,
            holo: alive(&device, &k._holo)?,
            muzzle: alive(&device, &k._muzzle)?,
            palm_glow: alive(&device, &k._palm_glow),
            effects: alive(&device, &k._effects)?,
            glow: held(&device, &k._glow_material)?,
            screen: held(&device, &k._screen_material),
            first_person: read(&device, &k.first_person),
            on_arms: read(&device, &k.on_arms),
            device,
        })
    }

    fn eye(&self) -> Option<&Gd<Camera3D>> {
        self.camera.as_ref().filter(|c| c.is_instance_valid())
    }
}

/// The figure the band was last fitted to: its bones and hand are looked up once.
struct Fitted {
    figure: InstanceId,
    skeleton: Gd<Skeleton3D>,
    elbow: i32,
    wrist: i32,
    hand: Option<Gd<Node3D>>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotWrist {
    k: Keys,
    parts: Option<Parts>,
    fitted: Option<Fitted>,
    time: f64,
    raised: bool,
    raise: f64,
    kick: f64,
    flash: f64,
    dip: f64,
    phase: f64,
    airborne: bool,
    lag: Vector2,
    sway: Vector3,
}

#[godot_api]
impl GSSimPlaylotWrist {
    /// Takes the parts `device` was built with.
    #[func]
    fn bind_parts(&mut self, device: Gd<Node3D>) {
        crate::calls::hit("GSSimPlaylotWrist.bind_parts");
        self.parts = Parts::of(&self.k, device);
    }

    /// Arm up and hologram open, or down and closed.
    #[func]
    fn set_raised(&mut self, up: bool) {
        crate::calls::hit("GSSimPlaylotWrist.set_raised");
        self.raised = up;
    }

    #[func]
    pub(super) fn is_raised(&self) -> bool {
        crate::calls::hit("GSSimPlaylotWrist.is_raised");
        self.raised
    }

    #[func]
    pub(super) fn raise_amount(&self) -> f64 {
        crate::calls::hit("GSSimPlaylotWrist.raise_amount");
        self.raise
    }

    /// A shot kicks the device back.
    #[func]
    fn kick(&mut self) {
        crate::calls::hit("GSSimPlaylotWrist.kick");
        self.kick = 1.0;
    }

    /// A mode change flashes the screen.
    #[func]
    fn flash(&mut self) {
        crate::calls::hit("GSSimPlaylotWrist.flash");
        self.flash = 1.0;
    }

    /// Motion for the first-person device from the player's own state: `velocity` in the camera's frame (x right, z
    /// back) and `turn`, the yaw and pitch change this frame in radians.
    #[func]
    pub(super) fn feed(&mut self, velocity: Vector3, grounded: bool, turn: Vector2, delta: f64) {
        crate::calls::hit("GSSimPlaylotWrist.feed");
        let speed = f64::from(Vector2::new(velocity.x, velocity.z).length());
        let mut amount = 0.0;
        let mut air = f64::from(velocity.y * 0.002).clamp(-0.02, 0.02);
        if grounded {
            self.phase += delta * (4.0 + speed * 1.6);
            amount = (speed / 6.0).clamp(0.0, 1.5);
            air = 0.0;
            if self.airborne {
                self.dip = 1.0;
            }
        }
        self.airborne = !grounded;
        self.dip = (self.dip - delta * 4.0).max(0.0);
        let back = (delta * 8.0).clamp(0.0, 1.0) as f32;
        let lag = (self.lag + turn * 0.5).lerp(Vector2::ZERO, back);
        self.lag = Vector2::new(lag.x.clamp(-0.06, 0.06), lag.y.clamp(-0.06, 0.06));
        let (sin, cos) = self.phase.sin_cos();
        let strafe = -f64::from(velocity.x).clamp(-8.0, 8.0) * 0.0015;
        let breath = (self.time * 1.4).sin() * 0.0015;
        let x = cos * 0.006 * amount + strafe - f64::from(self.lag.x) * 0.2;
        let y = sin.abs() * -0.008 * amount + breath + f64::from(self.lag.y) * 0.2;
        self.sway = Vector3::new(x as f32, (y - self.dip * 0.03 + air) as f32, 0.0);
    }

    /// One drawn frame, seen through `hands_fov`.
    #[func]
    fn frame(&mut self, delta: f64, hands_fov: f64) {
        crate::calls::hit("GSSimPlaylotWrist.frame");
        self.time += delta;
        self.kick = (self.kick - delta * 6.0).max(0.0);
        self.flash = (self.flash - delta * 3.0).max(0.0);
        let step = delta * RAISE_SPEED;
        let goal = if self.raised { 1.0 } else { 0.0 };
        self.raise += (goal - self.raise).clamp(-step, step);
        // Squared, so the kick settles into rest instead of stopping on a corner.
        let kick = self.kick * self.kick;
        self.pose(kick, hands_fov);
        let Some(parts) = &mut self.parts else {
            return;
        };
        // Hidden before it shrinks onto the screen: at the last collapse frames it lay over the band's display.
        let open = self.raise > 0.12;
        parts.holo.set_visible(open);
        if open {
            face_holo(parts, self.raise);
        }
        if let Some(screen) = &mut parts.screen {
            // The screen idles with a slow shimmer.
            let level = 0.82 + 0.1 * (self.time * 3.1).sin() + self.flash * 0.6;
            let level = level as f32;
            screen.set_albedo(Color::from_rgb(level, level, level));
        }
        // Idle glow breathes; a shot flares it.
        let idle = 1.6 + 0.4 * (self.time * 2.2).sin();
        parts
            .glow
            .set_emission_energy_multiplier((idle + kick * 3.0) as f32);
    }

    /// Fits the band to the solved right forearm of `arms` (`GSPlayerViewArms`) and the emitter to its real palm, after
    /// the arms' tick.
    #[func]
    pub(super) fn wear(&mut self, arms: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimPlaylotWrist.wear");
        let (Some(arms), Some(parts)) = (arms, &mut self.parts) else {
            return;
        };
        if !parts.on_arms {
            return;
        }
        refit(&self.k, &mut self.fitted, &arms);
        let fitted = self
            .fitted
            .as_ref()
            .filter(|f| f.elbow >= 0 && f.wrist >= 0 && read(&arms, &self.k.shown));
        parts.wear.set_visible(fitted.is_some());
        if let Some(fitted) = fitted {
            fit(parts, fitted, lens_of(&self.k, &arms));
            if parts.holo.is_visible() {
                face_holo(parts, self.raise);
            }
        }
    }

    /// A prop held this frame at `to` in `colour`: the palm's ring shows while this is called.
    #[func]
    pub(super) fn hold_to(&mut self, to: Vector3, colour: Color) {
        crate::calls::hit("GSSimPlaylotWrist.hold_to");
        let (k, Some(parts)) = (&self.k, &mut self.parts) else {
            return;
        };
        let from = parts.muzzle.get_global_position();
        write(&mut parts.effects, &k._hold, HOLD_LINGER);
        write(&mut parts.effects, &k._hold_at, facing(from, to - from));
        let ring = held::<MeshInstance3D>(&parts.effects, &k._hold_ring)
            .and_then(|ring| ring.get_material_override())
            .and_then(|m| m.try_cast::<StandardMaterial3D>().ok());
        if let Some(mut ring) = ring {
            ring.set_albedo(colour);
        }
    }
}

impl GSSimPlaylotWrist {
    /// Where the palm emitter's mouth is, in the world.
    pub(super) fn muzzle(&self) -> Option<Vector3> {
        let parts = self.parts.as_ref()?;
        Some(parts.muzzle.get_global_position())
    }

    fn pose(&mut self, kick: f64, hands_fov: f64) {
        let Some(parts) = &mut self.parts else {
            return;
        };
        let k = kick as f32;
        let (low, up, back, tip) = if parts.on_arms {
            // Eased by the arms' own reach; the kick and sway still ride the anchor.
            (ARMS_LOW, ARMS_UP, 0.02, 6.0)
        } else if parts.first_person {
            if parts.eye().is_some() {
                let camera = parts.camera.clone();
                let device = &mut parts.device;
                place(device, camera.as_ref(), hands_fov, 1.0, kick * 0.04);
            }
            (FP_LOW, FP_UP, 0.025, 4.0)
        } else {
            parts.arm.set_position(Vector3::new(0.0, 0.0, k * 0.02));
            return;
        };
        let t = self.raise.clamp(0.0, 1.0);
        let eased = (t * t * (3.0 - 2.0 * t)) as f32;
        let at = low.at.lerp(up.at, eased) + Vector3::new(0.0, 0.0, k * back) + self.sway;
        let turned = low.turned.lerp(up.turned, eased) + Vector3::new(k * tip, 0.0, 0.0);
        parts.arm.set_position(at);
        parts.arm.set_rotation_degrees(turned);
    }
}

fn face_holo(parts: &mut Parts, raise: f64) {
    let out = (1.0 - (1.0 - raise).powi(3)) as f32;
    // Squared, so by the frame the hologram hides it has shrunk to a speck.
    let size = Vector3::splat(0.04 + 0.96 * out * out);
    parts.holo.set_scale(size);
    let eye = parts.eye().filter(|_| parts.first_person).cloned();
    if let Some(camera) = eye {
        // Rises off the band to a fixed spot in view, so the arm's raise never brings it up to the eye.
        let above = Vector3::new(0.0, BAND_RADIUS + 0.08, 0.0);
        let from = parts.wear.get_global_transform() * above;
        let lens = camera.get_global_transform();
        let at = from.lerp(lens * HOLO_VIEW, out);
        parts.holo.set_global_position(at);
        let away = at - lens.origin;
        if away.length_squared() > 0.0001 {
            turn(&mut parts.holo, at + away, lens.basis.col_b());
        }
        return;
    }
    parts.holo.set_position(HOLO_ON_BAND);
    let viewer = viewer_of(&parts.device);
    if let Some(viewer) = viewer {
        let at = parts.holo.get_global_position();
        let mut to = viewer.get_global_position() - at;
        to.y = 0.0;
        if to.length_squared() > 0.0001 {
            turn(&mut parts.holo, at - to, Vector3::UP);
        }
    }
}

fn turn(holo: &mut Gd<Node3D>, target: Vector3, up: Vector3) {
    holo.look_at_ex(target).up(up).done();
}

/// The camera that draws `node`.
fn viewer_of(node: &Gd<Node3D>) -> Option<Gd<Camera3D>> {
    if !node.is_inside_tree() {
        return None;
    }
    node.get_viewport()?.get_camera_3d()
}

/// The arms' lens and the eye it scales about; None while it changes nothing.
fn lens_of(k: &Keys, arms: &Gd<Node3D>) -> Option<(f32, Transform3D)> {
    let hands: f64 = read(arms, &k.hands_fov);
    if hands <= 0.0 || !read::<bool>(arms, &k._detail_on) {
        return None;
    }
    let camera = viewer_of(arms)?;
    let neutral: f64 = read(arms, &k.lens_neutral);
    let scale = lens_scale(f64::from(camera.get_fov()), hands) / neutral;
    (scale != 1.0).then(|| (scale as f32, camera.get_global_transform()))
}

/// `world` moved where the arms' lens draws it.
fn lensed(lens: Option<(f32, Transform3D)>, world: Transform3D) -> Transform3D {
    let Some((k, eye)) = lens else {
        return world;
    };
    let scale = Basis::from_scale(Vector3::new(k, k, 1.0));
    eye * Transform3D::new(scale, Vector3::ZERO) * eye.affine_inverse() * world
}

/// Looks the forearm and the hand up again when the figure changed.
fn refit(k: &Keys, fitted: &mut Option<Fitted>, arms: &Gd<Node3D>) {
    let figure = alive::<Node3D>(arms, &k._arms);
    let id = figure.as_ref().map(Gd::instance_id);
    let same = fitted
        .as_ref()
        .is_some_and(|f| Some(f.figure) == id && f.skeleton.is_instance_valid());
    if same {
        return;
    }
    *fitted = None;
    let Some(mut figure) = figure.filter(|f| f.has_method(&k.skeleton)) else {
        return;
    };
    let skeleton = figure.call(&k.skeleton, &[]);
    let Ok(skeleton) = skeleton.try_to::<Gd<Skeleton3D>>() else {
        return;
    };
    let hand = read_array(arms, &k._hands)
        .iter_shared()
        .next()
        .and_then(|hand| hand.try_to::<Gd<Node3D>>().ok());
    *fitted = Some(Fitted {
        figure: figure.instance_id(),
        elbow: skeleton.find_bone("LowerArm.R"),
        wrist: skeleton.find_bone("Middle1.R"),
        skeleton,
        hand,
    });
}

/// Where bone `bone` is in the skeleton's space, from the poses as they stand now.
fn bone_at(skeleton: &Gd<Skeleton3D>, bone: i32) -> Vector3 {
    let mut at = skeleton.get_bone_pose(bone);
    let mut parent = skeleton.get_bone_parent(bone);
    while parent >= 0 {
        at = skeleton.get_bone_pose(parent) * at;
        parent = skeleton.get_bone_parent(parent);
    }
    at.origin
}

/// The band on the forearm and the emitter on the palm. Solved on the arms' pose, then moved where their lens draws it.
fn fit(parts: &mut Parts, fitted: &Fitted, lens: Option<(f32, Transform3D)>) {
    let to_world = fitted.skeleton.get_global_transform();
    let elbow = to_world * bone_at(&fitted.skeleton, fitted.elbow);
    let wrist = to_world * bone_at(&fitted.skeleton, fitted.wrist);
    let along = wrist - elbow;
    let length = along.length();
    if length < 0.001 {
        return;
    }
    let z = -along / length;
    let up = parts.arm.get_global_transform().basis.col_b();
    let y = (up - z * up.dot(z)).try_normalized().unwrap_or(Vector3::UP);
    let size = Vector3::splat(WRIST_FIT * length / BAND_RADIUS);
    let basis = Basis::from_cols(y.cross(z), y, z) * Basis::from_scale(size);
    let band = Transform3D::new(basis, wrist + z * (WRIST_BACK * length));
    parts.wear.set_global_transform(lensed(lens, band));
    let hand = fitted
        .hand
        .as_ref()
        .filter(|hand| hand.is_instance_valid() && hand.is_visible());
    if let Some(glow) = &mut parts.palm_glow {
        glow.set_visible(hand.is_some());
    }
    let Some(hand) = hand else {
        let palm = Transform3D::new(basis, wrist - z * (0.5 * length));
        parts.muzzle.set_global_position(lensed(lens, palm).origin);
        return;
    };
    let seat = Transform3D::new(Basis::IDENTITY, PALM_AT);
    let palm = lensed(lens, hand.get_global_transform() * seat);
    if let Some(glow) = &mut parts.palm_glow {
        glow.set_global_transform(palm);
    }
    let mouth = palm * Vector3::new(0.0, 0.0, 0.01);
    parts.muzzle.set_global_position(mouth);
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimPlaylotWristNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimPlaylotWristNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd();
        let _free = self.base_mut();
        if let Ok(mut wrist) = node.get("_wrist").try_to::<Gd<GSSimPlaylotWrist>>() {
            wrist.bind_mut().frame(delta, node.get("hands_fov").to());
        }
    }
}

#[godot_api]
impl GSSimPlaylotWristNode {
    /// A shot: the device kicks and the mode's effect leaves the palm along `aim` (world). Without one, the first-person
    /// device fires along the camera and a worn one along its emitter.
    #[func(gd_self)]
    fn kick(this: Gd<Self>, #[opt(default = Vector3::ZERO)] aim: Vector3) {
        crate::calls::hit("GSSimPlaylotWristNode.kick");
        let Ok(mut wrist) = this.get("_wrist").try_to::<Gd<GSSimPlaylotWrist>>() else {
            return;
        };
        wrist.bind_mut().kick();
        let Ok(muzzle) = this.get("_muzzle").try_to::<Gd<Node3D>>() else {
            return;
        };
        let Ok(mut effects) = this.get("_effects").try_to::<Gd<Node3D>>() else {
            return;
        };
        let aim = if aim.length_squared() < 0.0001 {
            let camera = this.get("_camera").try_to::<Gd<Camera3D>>().ok();
            let basis = camera.filter(Gd::is_instance_valid).map_or_else(
                || muzzle.get_global_transform().basis,
                |camera| camera.get_global_transform().basis,
            );
            -basis.col_c()
        } else {
            aim
        };
        let mode = StringName::from(&this.get("_mode").stringify());
        burst(&mut effects, &mode, muzzle.get_global_position(), aim);
    }
}
