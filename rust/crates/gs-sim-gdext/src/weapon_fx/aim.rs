//! `GSSimViewAim`: a first-person gun's way between the hip and its sights, one call a frame. The aim fraction, the
//! place of the Aim node, the growth of a scope drawn as its body, and what fades in or out with the aim (the fitted
//! sight, the rear rings, the stock) are worked out here and written back to the view model.
//!
//! The script still says which sight line, scope and rules the gun has: those change on a switch, not on a frame.

use godot::builtin::math::ApproxEq;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{BaseMaterial3D, Camera3D, GeometryInstance3D, MeshInstance3D, Node, Node3D};
use godot::prelude::*;
use gs_sim_hold::view_hands::{stow_weight, stowed};
use gs_sim_math::wrapf;

use crate::names::{held, names, read, write};
use crate::weapon_pose::GSSimWeaponPose;
use crate::world_hold::{gt, xf};

names!(AimNames {
    // The view model.
    art = "_art",
    pose = "_pose",
    pose_twin = "_native",
    aim_node = "_aim_node",
    aim_held = "_aim_held",
    aim_fraction = "_aim_fraction",
    reload_fraction = "_reload_fraction",
    cycle_t = "_cycle_t",
    gun_covered = "_gun_covered",
    zoom_level = "_zoom_level",
    sight = "_sight",
    sight_line = "_sight_line",
    sight_aim = "_sight_aim",
    grown = "_grown",
    relief = "scope_body_relief",
    ring_fade = "_ring_fade",
    rear_rings = "_rear_rings",
    ads_stock = "_ads_stock",
    sight_plugs = "_sight_plugs",
    animated = "_animated",
    holder = "_holder",
    look = "_look",
    look_seen = "_look_seen",
    strafe_given = "_strafe_given",
    sprinting = "_sprinting",
    sprint_pose,
    sprint = "_sprint",
    hands_fov,
    depth_comp = "hands_depth_comp",
    weapon = "_weapon",
    stow_w = "_stow_w",
    // The art.
    view_offset,
    view_rotation,
    view_scale,
    aim_offset,
    aim_rotation,
    aim_time,
    aim_arc,
    model_forward,
    cycle_style,
    ads_cut,
    // The pose.
    pose_aim = "_aim",
    pivot,
    aim_sway_scale,
    gun_strafe,
    pose_sprint = "_sprint",
    lens_share,
    // A fitted sight.
    window,
    shown,
    hip,
    glow,
});

thread_local! {
    static KEYS: AimNames = AimNames::default();
}

/// Lowering out of a scope takes at least this long, so the overlay and the zoom ease out over several frames.
const SCOPE_LOWER_TIME: f64 = 0.3;
/// The gun is hidden once the scope's picture is this far up, and drawn again below the second.
const GUN_HIDE_FRACTION: f64 = 0.5;
const GUN_SHOW_FRACTION: f64 = 0.02;
/// The aim time of a view with no art.
const BARE_AIM_TIME: f64 = 0.16;
/// Where the rear rings start to fade in, and are solid: later on the raise, whose narrow window fits inside one frame.
const RING_FADE_FROM: f64 = 0.1;
const RING_SOLID_AT: f64 = 0.35;
const RING_RAISE_SOLID_AT: f64 = 0.7;
/// Where the split-off stock starts to fade, and is gone.
const STOCK_FADE_FROM: f64 = 0.1;
const STOCK_GONE_AT: f64 = 0.5;
/// Where a glowing dot starts to show, and a red dot's glass does.
const DOT_FADE_FROM: f64 = 0.6;
const RED_SHOW_FROM: f64 = 0.35;
/// Seconds to blend the sprint carry in or out (smoothstepped): 0.2 hopped 0.2 m in three frames at 15 fps, and at 0.4
/// the gun still popped on its way.
const SPRINT_SECONDS: f64 = 0.6;
/// The look rate, degrees a second, one metre a second of walking ahead sways the gun by.
const AHEAD_SWAY: f64 = 25.0;
/// The lens the poses were authored under (vertical degrees), the depth of the gun's middle there, and the most the hands
/// are drawn closer (metres): gs-core's `GSViewLens`.
const LENS_FOV: f64 = 90.0;
const LENS_DEPTH: f64 = 0.55;
const LENS_PULL_IN: f64 = 0.1;
/// A sideways speed above this (m/s) is a teleport, not a strafe.
const STRAFE_MOST: f64 = 30.0;

pub(crate) fn ease(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

pub(crate) fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    if (to - from).abs() < 1e-9 {
        return if x <= from { 0.0 } else { 1.0 };
    }
    ease(((x - from) / (to - from)).clamp(0.0, 1.0))
}

pub(crate) fn toward(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else {
        from + (to - from).signum() * step
    }
}

/// How far up the scope's picture is at an aim of `fraction`.
pub(crate) fn surround(scoped: bool, start: f64, fraction: f64) -> f64 {
    if scoped {
        smoothstep(start, 1.0, fraction)
    } else {
        0.0
    }
}

/// Whether the gun is covered by the scope's picture, kept between the two limits.
fn covered(was: bool, up: f64) -> bool {
    if up >= GUN_HIDE_FRACTION {
        true
    } else if up <= GUN_SHOW_FRACTION {
        false
    } else {
        was
    }
}

/// The aim fraction after `delta` seconds toward `target`.
fn moved(fraction: f64, target: f64, delta: f64, time: f64, scoped: bool) -> f64 {
    let time = if target <= 0.0 && scoped && fraction > 0.0 {
        time.max(SCOPE_LOWER_TIME)
    } else {
        time
    };
    toward(fraction, target, delta / time.max(0.01))
}

/// The share of a pose's sideways and upward move kept so it lands where it was authored: a narrow `hands` lens drawn
/// near (`depth_comp` 0) magnifies the gun and each move with it. 1 with full depth compensation.
fn move_share(hands: f64, depth_comp: f64) -> f64 {
    if hands <= 1.0 || hands >= 179.0 {
        return 1.0;
    }
    let size = (LENS_FOV.to_radians() * 0.5).tan() / (hands.to_radians() * 0.5).tan();
    if size == 1.0 {
        return 1.0;
    }
    let depth = LENS_DEPTH + ((size - 1.0) * LENS_DEPTH * depth_comp).max(-LENS_PULL_IN);
    depth / (LENS_DEPTH * size)
}

fn lens_share(view: &Gd<Node3D>, k: &AimNames) -> f64 {
    let under_camera = view
        .get_parent()
        .is_some_and(|parent| parent.try_cast::<Camera3D>().is_ok());
    if under_camera {
        move_share(read(view, &k.hands_fov), read(view, &k.depth_comp))
    } else {
        1.0
    }
}

/// Turns `forward` to -Z.
pub(crate) fn orientation(forward: Vector3) -> Basis {
    let forward = forward.normalized_or_zero();
    let ahead = Vector3::new(0.0, 0.0, -1.0);
    if forward.approx_eq(&ahead) {
        return Basis::IDENTITY;
    }
    let back = || Basis::from_axis_angle(Vector3::UP, std::f32::consts::PI);
    if forward.approx_eq(&-ahead) {
        return back();
    }
    let axis = forward.cross(ahead);
    if axis.length_squared() < 0.000_001 {
        return back();
    }
    Basis::from_axis_angle(axis.normalized(), forward.angle_to(ahead))
}

pub(crate) fn scaled(basis: Basis, by: f64) -> Basis {
    basis.scaled(Vector3::splat(by as f32))
}

pub(crate) fn degrees(turn: Vector3) -> Basis {
    let turn = Vector3::new(
        turn.x.to_radians(),
        turn.y.to_radians(),
        turn.z.to_radians(),
    );
    Basis::from_euler(EulerOrder::YXZ, turn)
}

/// The gun's origin with the ocular's depth before the eye shrinking by an even ratio and its screen place moving
/// evenly, so the eyepiece grows steadily.
fn body_origin(
    now: &Transform3D,
    hip: &Transform3D,
    sight: &Transform3D,
    ocular: Vector3,
    eye: Vector3,
    f: f64,
) -> Vector3 {
    let from = *hip * ocular - eye;
    let to = *sight * ocular - eye;
    if from.z >= 0.0 || to.z >= 0.0 {
        return now.origin;
    }
    let f = f as f32;
    let depth = -from.z * (to.z / from.z).powf(f);
    let screen = (Vector2::new(from.x, from.y) / -from.z).lerp(Vector2::new(to.x, to.y) / -to.z, f);
    eye + Vector3::new(screen.x * depth, screen.y * depth, -depth) - now.basis * ocular
}

/// The live nodes of the list `name`.
fn nodes(of: &Gd<Node3D>, name: &StringName) -> Vec<Gd<Node3D>> {
    let Ok(list) = of.get(name).try_to::<AnyArray>() else {
        return Vec::new();
    };
    (0..list.len())
        .filter_map(|i| list.at(i).try_to::<Option<Gd<Node3D>>>().ok().flatten())
        .collect()
}

fn set_clear(of: Gd<Node>, clear: f64) {
    for child in of.get_children().iter_shared() {
        set_clear(child, clear);
    }
    if let Ok(mut shape) = of.try_cast::<GeometryInstance3D>() {
        shape.set_transparency(clear as f32);
    }
}

fn child(of: &Gd<Node3D>, name: &str) -> Option<Gd<Node3D>> {
    of.try_get_node_as::<Node3D>(name)
}

fn meta<T: FromGodot>(of: &Gd<Node3D>, name: &StringName, otherwise: T) -> T {
    if !of.has_meta(name) {
        return otherwise;
    }
    of.get_meta(name).try_to_relaxed().unwrap_or(otherwise)
}

/// The red-dot root `sight` is or holds. By its meta, not its name: added beside the last gun's it is renamed.
fn red_root(sight: &Gd<Node3D>, k: &AimNames) -> Option<Gd<Node3D>> {
    if sight.has_meta(&k.window) {
        return Some(sight.clone());
    }
    sight
        .get_children()
        .iter_shared()
        .filter_map(|c| c.try_cast::<Node3D>().ok())
        .find(|c| c.has_meta(&k.window))
}

/// Shows a glowing dot under `sight` by the aim: none at the hip, full at the eye.
pub(crate) fn fade_dot(sight: &Gd<Node3D>, f: f64) {
    let Some(mut dot) = sight.try_get_node_as::<MeshInstance3D>("SightDot") else {
        return;
    };
    let alpha = ((f - DOT_FADE_FROM) / (1.0 - DOT_FADE_FROM)).clamp(0.0, 1.0);
    dot.set_visible(alpha > 0.0);
    if let Some(mut material) = dot
        .get_material_override()
        .and_then(|m| m.try_cast::<BaseMaterial3D>().ok())
    {
        let mut color = material.get_albedo();
        color.a = alpha as f32;
        material.set_albedo(color);
    }
}

/// Shows what is lit in `sight` by the aim: none at the hip, full at the eye.
fn fade_sight(sight: &Gd<Node3D>, f: f64, k: &AimNames) {
    if let Some(mut red) = red_root(sight, k) {
        let shown = f >= RED_SHOW_FROM;
        red.set_meta(&k.shown, &shown.to_variant());
        if let Some(mut lens) = child(&red, "Lens") {
            lens.set_visible(shown);
        }
        // The tracking shows the reticle again each frame while it is on the axis.
        if !shown && let Some(mut reticle) = child(&red, "Reticle") {
            reticle.set_visible(false);
        }
        // Over a gun whose top is well under its line the whole sight floats at the hip: all of it waits.
        if !meta(&red, &k.hip, true) {
            for part in ["Housing", "Rim"] {
                if let Some(mut piece) = child(&red, part) {
                    piece.set_visible(shown);
                }
            }
        }
    }
    fade_dot(sight, f);
}

/// Keeps a red dot on its axis as seen from `eye` (holder space), and hides it once that leaves the window.
pub(crate) fn track(sight: &Gd<Node3D>, eye: Vector3) {
    KEYS.with(|k| track_sight(sight, eye, k));
}

fn track_sight(sight: &Gd<Node3D>, eye: Vector3, k: &AimNames) {
    let Some(red) = red_root(sight, k) else {
        return;
    };
    let Some(mut dot) = child(&red, "Reticle") else {
        return;
    };
    let local = red.get_transform().affine_inverse() * eye;
    // In the root's frame the axis is +Y and the window is the plane y = 0: the dot is the eye's foot on it.
    dot.set_position(Vector3::new(local.x, 0.0, local.z));
    let seen = meta(&red, &k.shown, true)
        && meta(&dot, &k.glow, 0.0_f64) > 0.0
        && f64::from(Vector2::new(local.x, local.z).length()) < meta(&red, &k.window, 0.0_f64);
    dot.set_visible(seen);
}

/// The scope drawn as its body: `[centre Vector3 (model metres), radius, share of the picture its circle takes]`.
struct Ocular {
    centre: Vector3,
    radius: f64,
    circle: f64,
}

impl Ocular {
    fn of(row: &AnyArray) -> Option<Self> {
        if row.len() < 3 {
            return None;
        }
        Some(Self {
            centre: row.at(0).try_to().ok()?,
            radius: row.at(1).try_to().ok()?,
            circle: row.at(2).try_to().ok()?,
        })
    }

    /// How many times larger than its view scale the gun is drawn at full aim, so the ocular fills the lens circle.
    fn growth(&self, view: &Gd<Node3D>, relief: f64, view_scale: f64) -> f64 {
        let fov = view
            .get_parent()
            .and_then(|p| p.try_cast::<Camera3D>().ok())
            .map_or(75.0, |c| f64::from(c.get_fov()));
        let mut share = 1.0;
        if view.is_inside_tree()
            && let Some(port) = view.get_viewport()
        {
            let size = port.get_visible_rect().size;
            if size.y > 0.0 {
                share = f64::from(size.x.min(size.y) / size.y);
            }
        }
        let want = relief * (fov.to_radians() * 0.5).tan() * self.circle * share;
        let across = f64::from(view.get_scale().x.abs());
        let lens = if across < 0.000_01 { 1.0 } else { across };
        (want / (self.radius * lens * view_scale.max(0.001))).max(0.001)
    }
}

/// How a view was carried since its last frame.
#[derive(Default)]
pub(crate) struct Carry {
    last_look: Vector2,
    last_origin: Vector3,
    origin_seen: bool,
}

impl Carry {
    /// The look's turn in x and y (degrees; y carries the forward walk too), and the sideways speed in z (m/s).
    pub(crate) fn step(&mut self, view: &mut Gd<Node3D>, delta: f64) -> Vector3 {
        KEYS.with(|k| {
            let look: Vector2 = read(view, &k.look);
            let turned = if read::<bool>(view, &k.look_seen) {
                // Yaw wraps: from 179 to -179 degrees is two degrees of movement.
                let yaw = f64::from(look.x) - f64::from(self.last_look.x);
                Vector2::new(wrapf(yaw, -180.0, 180.0) as f32, look.y - self.last_look.y)
            } else {
                write(view, &k.look_seen, true);
                Vector2::ZERO
            };
            self.last_look = look;
            let (side, ahead) = self.moved(view, delta);
            let given: f64 = read(view, &k.strafe_given);
            let strafe = if given.is_nan() { side } else { given };
            // Walking forward carries the gun down and backing off lifts it, the way a turn would.
            let dip = (ahead * AHEAD_SWAY * delta) as f32;
            Vector3::new(turned.x, turned.y + dip, strafe as f32)
        })
    }

    /// The camera's speed across its right axis and along its view, m/s; a jump of the camera counts as none.
    fn moved(&mut self, view: &Gd<Node3D>, delta: f64) -> (f64, f64) {
        if !view.is_inside_tree() {
            return (0.0, 0.0);
        }
        let at = view.get_global_transform();
        let moved = at.origin - self.last_origin;
        let seen = std::mem::replace(&mut self.origin_seen, true);
        self.last_origin = at.origin;
        if !seen || delta <= 0.0 {
            return (0.0, 0.0);
        }
        let along = |axis: Vector3| {
            let speed = f64::from(moved.dot(axis.normalized_or_zero())) / delta;
            if speed.abs() < STRAFE_MOST {
                speed
            } else {
                0.0
            }
        };
        (along(at.basis.col_a()), -along(at.basis.col_c()))
    }
}

/// One per view model.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewAim {
    /// The aim at the last fade: the rings fade over a wider span on the way up.
    ring_aim: f64,
    /// The gun last taken out, and how many frames it has stood at the hip.
    hip_art: Option<InstanceId>,
    hip_frames: u8,
    carry: Carry,
}

#[godot_api]
impl GSSimViewAim {
    /// One frame of the aim. `ocular` is empty unless the scope is drawn as its body; `rules` is empty without aim
    /// rules, else `[[aim time (0 = the art's), sway, where the scope's picture starts], strafe row]`.
    #[func]
    pub(crate) fn advance(
        &mut self,
        mut view: Gd<Node3D>,
        delta: f64,
        can_aim: bool,
        scoped: bool,
        ocular: AnyArray,
        rules: AnyArray,
    ) {
        crate::calls::hit("GSSimViewAim.advance");
        KEYS.with(|k| {
            let art = held::<Object>(&view, &k.art);
            let pose = held::<Object>(&view, &k.pose);
            let mut time = art.as_ref().map_or(BARE_AIM_TIME, |a| read(a, &k.aim_time));
            let running = read::<bool>(&view, &k.sprinting) && read::<bool>(&view, &k.sprint_pose);
            let sprint = toward(
                read(&view, &k.sprint),
                if running { 1.0 } else { 0.0 },
                delta / SPRINT_SECONDS,
            );
            write(&mut view, &k.sprint, sprint);
            if let Some(mut pose) = pose.clone() {
                write(&mut pose, &k.pose_sprint, ease(sprint).clamp(0.0, 1.0));
                write(&mut pose, &k.lens_share, lens_share(&view, k));
            }
            let mut start = 0.6;
            if rules.len() >= 2
                && let Ok(row) = rules.at(0).try_to::<PackedFloat64Array>()
                && let &[ruled, sway, from] = row.as_slice()
            {
                if ruled > 0.0 {
                    time = ruled;
                }
                start = from;
                if let Some(mut pose) = pose.clone() {
                    write(&mut pose, &k.aim_sway_scale, sway);
                    pose.set(&k.gun_strafe, &rules.at(1));
                }
            }
            // A reload lowers the aim: its keys turn the gun about the rear sight, centimetres from the eye.
            let reload: f64 = read(&view, &k.reload_fraction);
            let reloading = reload > 0.0 && reload < 1.0;
            // A scoped bolt gun leaves the scope while its bolt is worked and looks through it again after.
            let cycling = scoped
                && read::<f64>(&view, &k.cycle_t) >= 0.0
                && art
                    .as_ref()
                    .is_some_and(|a| read::<StringName>(a, &k.cycle_style) == "bolt");
            let up = read::<bool>(&view, &k.aim_held) && can_aim && !reloading && !cycling;
            if !can_aim {
                write(&mut view, &k.aim_held, false);
            }
            let fraction = if self.hip_unsettled(art.as_ref(), k) {
                0.0
            } else {
                let target = if up { 1.0 } else { 0.0 };
                moved(read(&view, &k.aim_fraction), target, delta, time, scoped)
            };
            write(&mut view, &k.aim_fraction, fraction);
            let was: bool = read(&view, &k.gun_covered);
            let now = covered(was, surround(scoped, start, fraction));
            if now != was {
                write(&mut view, &k.gun_covered, now);
            }
            if fraction <= 0.0 {
                // Every new look through the scope starts at its widest.
                write(&mut view, &k.zoom_level, 0_i64);
            }
            let eased = ease(fraction);
            if let Some(mut pose) = pose {
                write(&mut pose, &k.pose_aim, eased.clamp(0.0, 1.0));
            }
            self.place(&mut view, eased, &ocular, k);
        });
    }

    /// Puts the gun `f` of the way from its hip hold to its aim hold, and tells the pose where a kick turns it about.
    #[func]
    pub(crate) fn apply(&mut self, mut view: Gd<Node3D>, f: f64, ocular: AnyArray) {
        crate::calls::hit("GSSimViewAim.apply");
        KEYS.with(|k| self.place(&mut view, f, &ocular, k));
    }

    /// How the view was carried this frame: the look's turn in x and y (degrees), and the sideways speed in z (m/s).
    #[func]
    pub(crate) fn carried(&mut self, mut view: Gd<Node3D>, delta: f64) -> Vector3 {
        crate::calls::hit("GSSimViewAim.carried");
        self.carry.step(&mut view, delta)
    }

    /// The share of a pose's move the hands' lens keeps.
    #[func]
    pub(crate) fn lens_share(&self, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewAim.lens_share");
        KEYS.with(|k| lens_share(&view, k))
    }

    /// Stands the Animated node at the pose's `offset`, on its way from the common stowed pose while the gun is `deploy`
    /// of the way up.
    #[func]
    pub(crate) fn rest(&self, mut view: Gd<Node3D>, offset: Transform3D, deploy: f64) {
        crate::calls::hit("GSSimViewAim.rest");
        KEYS.with(|k| {
            let w = if held::<Object>(&view, &k.art).is_some() {
                stow_weight(deploy)
            } else {
                0.0
            };
            write(&mut view, &k.stow_w, w);
            let Some(mut animated) = held::<Node3D>(&view, &k.animated) else {
                return;
            };
            let mut at = offset;
            if w > 0.0 {
                let mut below = Transform3D::IDENTITY;
                for name in [&k.aim_node, &k.holder, &k.weapon] {
                    if let Some(part) = held::<Node3D>(&view, name) {
                        below = below * part.get_transform();
                    }
                }
                at = gt(stowed(&xf(offset), &xf(below), w));
            }
            animated.set_transform(at);
        });
    }

    /// Keeps the fitted red dot on its axis as seen from the eye, once the gun is placed.
    #[func]
    pub(crate) fn track(&self, view: Gd<Node3D>) {
        crate::calls::hit("GSSimViewAim.track");
        KEYS.with(|k| {
            let Some(sight) = held::<Node3D>(&view, &k.sight) else {
                return;
            };
            let mut at = view.get_transform();
            for name in [&k.animated, &k.aim_node, &k.holder] {
                let Some(part) = held::<Node3D>(&view, name) else {
                    return;
                };
                at = at * part.get_transform();
            }
            track_sight(&sight, at.affine_inverse().origin, k);
        });
    }

    /// Shows a fitted sight by the aim fraction `f`.
    #[func]
    fn fade_sight(&self, sight: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimViewAim.fade_sight");
        KEYS.with(|k| fade_sight(&sight, f, k));
    }

    /// Keeps the red dot under `sight` on its axis as seen from `eye` (holder space).
    #[func]
    fn track_sight(&self, sight: Gd<Node3D>, eye: Vector3) {
        crate::calls::hit("GSSimViewAim.track_sight");
        KEYS.with(|k| track_sight(&sight, eye, k));
    }

    /// The red-dot root `sight` is or holds, else null.
    #[func]
    fn red_of(&self, sight: Gd<Node3D>) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimViewAim.red_of");
        KEYS.with(|k| red_root(&sight, k))
    }
}

impl GSSimViewAim {
    /// Whether a gun whose tube is cut from the aim has yet to stand at the hip: its first frame is drawn before its
    /// parts are in place, so the aim waits two frames.
    fn hip_unsettled(&mut self, art: Option<&Gd<Object>>, k: &AimNames) -> bool {
        let id = art.map(|a| a.instance_id());
        if self.hip_art != id {
            self.hip_art = id;
            self.hip_frames = 0;
        }
        let Some(art) = art else {
            return false;
        };
        if self.hip_frames >= 2
            || !art
                .get(&k.ads_cut)
                .try_to::<AnyDictionary>()
                .is_ok_and(|cut| cut.contains_key("past"))
        {
            return false;
        }
        self.hip_frames += 1;
        true
    }

    fn place(&mut self, view: &mut Gd<Node3D>, f: f64, ocular: &AnyArray, k: &AimNames) {
        let (Some(art), Some(mut node)) = (
            held::<Object>(view, &k.art),
            held::<Node3D>(view, &k.aim_node),
        ) else {
            return;
        };
        let pose = held::<Object>(view, &k.pose);
        let pivot = |at: Vector3| {
            if let Some(mut pose) = pose {
                write(&mut pose, &k.pivot, at);
            }
        };
        let turned = orientation(read(&art, &k.model_forward));
        let view_scale: f64 = read(&art, &k.view_scale);
        let hip = Transform3D::new(
            scaled(turned * degrees(read(&art, &k.view_rotation)), view_scale),
            read(&art, &k.view_offset),
        );
        if let Some(sight) = held::<Node3D>(view, &k.sight) {
            fade_sight(&sight, f, k);
        }
        self.fade_rings(view, f, k);
        fade_stock(view, f, k);
        if f <= 0.0 {
            node.set_transform(Transform3D::IDENTITY);
            pivot(hip.origin);
            return;
        }

        let weight = f as f32;
        let relief: f64 = read(view, &k.relief);
        let ocular = Ocular::of(ocular);
        let grow = ocular
            .as_ref()
            .map_or(1.0, |o| o.growth(view, relief, view_scale));
        let grown = 1.0 + (grow - 1.0) * f;
        write(view, &k.grown, grown);
        // The eye is where the camera is, in the view's space (a view lens pulls the view along z).
        let eye = Vector3::new(0.0, 0.0, -view.get_position().z);
        // The pose shrinks aimed motion by how close the eye is.
        if let Some(twin) =
            held::<Object>(view, &k.pose).and_then(|pose| held::<Object>(&pose, &k.pose_twin))
            && let Ok(mut twin) = twin.try_cast::<GSSimWeaponPose>()
        {
            twin.bind_mut().set_sight_eye(f64::from(eye.z));
        }
        let line = view
            .get(&k.sight_line)
            .try_to::<AnyDictionary>()
            .ok()
            .filter(|line| !line.is_empty());
        let sight = if let Some(o) = &ocular {
            // Straight down the view, that much nearer than the relief.
            let basis = scaled(turned, view_scale);
            let ahead = Vector3::new(0.0, 0.0, (-relief / grow) as f32);
            Transform3D::new(basis, eye + ahead - basis * o.centre)
        } else if line.is_some() {
            read::<Transform3D>(view, &k.sight_aim)
        } else {
            Transform3D::new(
                scaled(turned * degrees(read(&art, &k.aim_rotation)), view_scale),
                read(&art, &k.aim_offset),
            )
        };
        let from = hip.basis.orthonormalized().get_quaternion();
        let turn = from.slerp(sight.basis.orthonormalized().get_quaternion(), weight);
        let mut now = Transform3D::new(
            scaled(Basis::from_quaternion(turn), view_scale),
            hip.origin.lerp(sight.origin, weight),
        );
        if let Some(o) = &ocular {
            now.origin = body_origin(&now, &hip, &sight, o.centre, eye, f);
            // Grown about the eye the gun looks the same, only nearer: the ocular ends past the near plane.
            let about = Transform3D::new(scaled(Basis::IDENTITY, grown), eye - eye * grown as f32);
            now = about * now;
        } else {
            let arc: f64 = read(&art, &k.aim_arc);
            if arc > 0.0 {
                now.origin.z -= (arc * (std::f64::consts::PI * f).sin()) as f32;
            }
        }
        node.set_transform(now * hip.affine_inverse());
        // Aimed, the kick turns about the rear sight, not the grip, or the sight picture jumps up the screen.
        let rear = match (&ocular, line) {
            (Some(o), _) => Some(o.centre),
            (None, Some(line)) => line.get("rear").and_then(|v| v.try_to::<Vector3>().ok()),
            _ => None,
        };
        pivot(rear.map_or(now.origin, |r| now.origin.lerp(now * r, weight)));
    }

    /// The rear rings: hidden at the hip, see-through as the gun rises, solid at the sights.
    fn fade_rings(&mut self, view: &mut Gd<Node3D>, f: f64, k: &AimNames) {
        let raising = f > std::mem::replace(&mut self.ring_aim, f);
        let solid_at = if raising {
            RING_RAISE_SOLID_AT
        } else {
            RING_SOLID_AT
        };
        let clear = 1.0 - smoothstep(RING_FADE_FROM, solid_at, f);
        let last: f64 = read(view, &k.ring_fade);
        if (clear - last).abs() < 0.000_01 {
            return;
        }
        write(view, &k.ring_fade, clear);
        for mut ring in nodes(view, &k.rear_rings) {
            ring.set_visible(clear < 1.0);
            set_clear(ring.upcast(), clear);
        }
    }
}

/// Fades out what only the hip draws: the stock split off the gun, and what the sight hole took out of it.
fn fade_stock(view: &Gd<Node3D>, f: f64, k: &AimNames) {
    let clear = smoothstep(STOCK_FADE_FROM, STOCK_GONE_AT, f);
    if let Some(mut stock) = held::<Node3D>(view, &k.ads_stock) {
        stock.set_visible(clear < 1.0);
        set_clear(stock.upcast(), clear);
    }
    for plug in nodes(view, &k.sight_plugs) {
        if let Ok(mut plug) = plug.try_cast::<GeometryInstance3D>() {
            plug.set_visible(clear < 1.0);
            plug.set_transparency(clear as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_is_lowered_slowly_and_raised_at_its_own_time() {
        assert!((moved(0.0, 1.0, 0.08, 0.16, true) - 0.5).abs() < 1e-9);
        assert!((moved(1.0, 0.0, 0.15, 0.16, true) - 0.5).abs() < 1e-9);
        assert_eq!(moved(1.0, 0.0, 0.16, 0.16, false), 0.0);
    }

    #[test]
    fn a_near_narrow_lens_cuts_a_move_by_its_size() {
        assert!((move_share(60.0, 1.0) - 1.0).abs() < 1e-9);
        assert!((move_share(60.0, 0.0) - 30_f64.to_radians().tan()).abs() < 1e-9);
        assert!((move_share(90.0, 0.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_gun_stays_covered_between_the_limits() {
        assert!(covered(false, 0.5));
        assert!(covered(true, 0.2));
        assert!(!covered(false, 0.2));
        assert!(!covered(true, 0.02));
    }

    #[test]
    fn the_model_forward_turns_ahead() {
        for forward in [Vector3::RIGHT, Vector3::UP, Vector3::new(0.0, 0.0, 1.0)] {
            let ahead = orientation(forward) * forward;
            assert!(ahead.distance_to(Vector3::new(0.0, 0.0, -1.0)) < 1e-5);
        }
    }
}
