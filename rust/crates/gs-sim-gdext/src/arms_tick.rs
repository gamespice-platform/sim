//! One tick of the first-person arms (gs-player-char's `GSPlayerViewArms`), whole: gather, solve and write back. The node
//! keeps its settings and its state as script fields, so tools and hosts read them as before; only one-time work (the fit,
//! the bone tables, a clip's trunk) is asked of the script.

mod bind;
pub(crate) mod build;
mod debug;
pub(crate) mod held_view;
use crate::arms::{GSSimViewArms, pxf, v3};
use crate::arms_hands::hold;
use crate::arms_pass::engine_v;
use crate::names::{held, names, read, write};
use crate::view_hand::GSSimViewHand;
use godot::classes::{Camera3D, Engine, MeshInstance3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_arms::hands::{NOWHERE, kept_deep, mitt_wrist, scale_y, wrist};
use std::rc::Rc;

names!(Keys {
    arms = "_arms",
    shown,
    build_stage = "_build_stage",
    grip = "_grip",
    downed = "_downed",
    unarmed_guard,
    run,
    run_phase,
    show_idle_left_arm,
    swap_cut = "_swap_cut",
    swap_hid = "_swap_hid",
    swap_held = "_swap_held",
    swap_frame = "_swap_frame",
    swap_left = "_swap_left",
    swap_start = "_swap_start",
    swap_near = "_swap_near",
    swap_skeleton = "_swap_skeleton",
    swap_bones = "_swap_bones",
    swap_wrists = "_swap_wrists",
    swap_ease,
    fold = "_fold",
    ticks = "_ticks",
    phase = "_phase",
    sway = "_sway",
    breath_amplitude,
    bob_amplitude,
    fitted = "_fitted",
    base = "_base",
    fit = "_fit",
    scaled_skeleton = "_scaled_skeleton",
    scaled_bones = "_scaled_bones",
    mitt_sent = "_mitt_sent",
    left_sent = "_left_sent",
    bones = "_bones",
    fingers = "_fingers",
    fore = "_fore",
    forearm_scale,
    real_hands,
    hands = "_hands",
    hand_scale,
    detail_on = "_detail_on",
    palm_x = "_palm_x",
    support_forearm_girth,
    one_arm_mesh = "_one_arm_mesh",
    two_arm_mesh = "_two_arm_mesh",
    arm_skeleton = "_arm_skeleton",
    arm_left = "_arm_left",
    arm_upper_r = "_arm_upper_r",
    arm_lower_r = "_arm_lower_r",
    trunk_hold = "_trunk_hold",
    trunk_skeleton = "_trunk_skeleton",
    trunk_clip = "_trunk_clip",
    trunk_bind = "_trunk_bind",
    delta = "_delta",
    right = "_right",
    left = "_left",
    bind_reach = "_bind_reach",
    pass_bones = "_pass_bones",
    pass_moved = "_pass_moved",
    pass_left = "_pass_left",
    free_left = "_free_left",
    wrists = "_wrists",
    hand_poses,
    throw_grip,
    cycle_grip,
    bolt_grip,
    palm_offset,
    unarmed_grip = "_unarmed_grip",
    unarmed_left = "_unarmed_left",
    unarmed_rest = "_unarmed_rest",
    unarmed_pump,
    unarmed_follow_rate,
    run_left,
    run_left_pump,
    held_scale,
    hand_size,
    hand_min_depth,
    hand_max_life,
    hand_life = "_hand_life",
    hand_too_big = "_hand_too_big",
    report_size = "_report_size",
    finger_rate,
    extend_reach,
    hold_clear_turn,
    max_lean,
    lean_shoulder_ahead,
    reach_extend_max,
    reach_forearm_max,
    extend_scale = "_extend_scale",
    cut_past_shoulder = "_cut_past_shoulder",
    keep_arms_clear,
    arm_radius,
    elbow_pole,
    support_elbow_pole,
    leaned = "_leaned",
    last_pole_right = "_last_pole_right",
    last_pole_left = "_last_pole_left",
    pole_speed_right = "_pole_speed_right",
    pole_speed_left = "_pole_speed_left",
    turn_right = "_turn_right",
    turn_left = "_turn_left",
    reach_extended_right,
    reach_extended_left,
    hand_gap_right,
    hand_gap_left,
    arm_depth_right,
    arm_depth_left,
    debug_pose,
    draw_pass = "_draw_pass",
    draw_depth,
    depth_sent = "_depth_sent",
    lens_sent = "_lens_sent",
    hands_fov,
    lens_neutral,
    hide_until_fitted,
    // The figure.
    animate,
    skeleton,
    mesh,
    clip,
    // The grip.
    anchor,
    support,
    kind,
    support_kind,
    forward,
    up,
    grip_forward,
    grip_up,
    support_forward,
    support_up,
    grip_at = "grip",
    bounds,
    measured = "_measured",
    bounds_local,
    // A real hand.
    hand_skeleton = "_skeleton",
    hand_native = "_native",
    hand_mesh = "_mesh",
    hand_right = "right",
    // Materials and pose rows.
    palm_from,
    depth_param = "draw_depth",
    eye_param = "draw_eye",
    lens_param = "draw_lens",
    firing,
    palm,
    pose_fingers = "fingers",
    centre,
    thumb,
    index,
    middle,
    ring,
    pinky,
    spread,
    size,
    rifle,
    knife,
    knife_throw,
    bolt_knob,
    fists,
});

thread_local! {
    static KEYS: Rc<Keys> = Rc::new(Keys::default());
}

/// Ticks the arms animate before they are fitted, and again before they are shown.
const FIT_TICKS: i64 = 3;
const FORE_RATE: f64 = 2.0;
const HIDDEN: f32 = 0.001;
const LEAN_RATE: f64 = 1.2;
const SHOULDER_HIDE_MARGIN: f64 = 0.06;
const LEFT_REST: Vector3 = Vector3::new(-0.25, 0.9, 0.1);
const LIMB: [&str; 5] = ["Shoulder", "UpperArm", "LowerArm", "Hand", "Middle1"];

const AIM_REAL: i64 = 1;
const AIM_TWO: i64 = 2;
const AIM_UNARMED: i64 = 4;
const AIM_FREE: i64 = 8;

const PASS_EXTEND: i64 = 1;
const PASS_HOLD: i64 = 2;
const PASS_LEAN: i64 = 4;
const PASS_TWO: i64 = 8;
const PASS_FREE: i64 = 16;
const PASS_EYE: i64 = 32;
const PASS_LEFT: i64 = 64;

fn move_toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + (to - from).signum() * by
    }
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A bone table of the script, whichever kind of array holds it.
fn ints(of: &Gd<Node3D>, name: &StringName) -> Vec<i32> {
    let value = of.get(name);
    if let Ok(packed) = value.try_to::<PackedInt32Array>() {
        return packed.to_vec();
    }
    value
        .try_to::<Array<i64>>()
        .map(|list| list.iter_shared().map(|i| i as i32).collect())
        .unwrap_or_default()
}

/// One hand's pose row, with the keys it really has.
#[derive(Clone, Copy, Default)]
struct Row {
    any: bool,
    /// Palm, fingers, centre.
    seat: [Option<Vector3>; 3],
    /// Thumb, index, middle, ring, pinky.
    digits: [Option<Vector3>; 5],
    spread: Option<f64>,
    size: Option<f64>,
}

impl Row {
    fn read(dict: &VarDictionary, k: &Keys) -> Self {
        let at = |name: &StringName| dict.get(name).and_then(|v| v.try_to::<Vector3>().ok());
        let number = |name: &StringName| {
            let v = dict.get(name)?;
            v.try_to::<f64>()
                .ok()
                .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        };
        Self {
            any: !dict.is_empty(),
            seat: [at(&k.palm), at(&k.pose_fingers), at(&k.centre)],
            digits: [
                at(&k.thumb),
                at(&k.index),
                at(&k.middle),
                at(&k.ring),
                at(&k.pinky),
            ],
            spread: number(&k.spread),
            size: number(&k.size),
        }
    }

    /// This row eased toward `to`; keys only `to` has are left out, but for the size.
    fn blend(self, to: Self, t: f64) -> Self {
        if t <= 0.0 || t.is_nan() || !to.any {
            return self;
        }
        if t >= 1.0 {
            return to;
        }
        let place = |a: Option<Vector3>, b: Option<Vector3>| match (a, b) {
            (Some(a), Some(b)) => Some(a.lerp(b, t as f32)),
            _ => a,
        };
        let mut out = self;
        for i in 0..3 {
            out.seat[i] = place(self.seat[i], to.seat[i]);
        }
        for i in 0..5 {
            out.digits[i] = place(self.digits[i], to.digits[i]);
        }
        if let (Some(a), Some(b)) = (self.spread, to.spread) {
            out.spread = Some(a + (b - a) * t);
        }
        if let Some(b) = to.size {
            let a = self.size.unwrap_or(1.0);
            out.size = Some(a + (b - a) * t);
        }
        out
    }

    /// This row with the digits `pinch` has.
    fn pinched(self, pinch: &Self) -> Self {
        let mut out = self;
        for i in 0..5 {
            out.digits[i] = pinch.digits[i].or(self.digits[i]);
        }
        out.spread = pinch.spread.or(self.spread);
        out
    }

    fn palm(&self) -> Vector3 {
        self.seat[0].unwrap_or(Vector3::LEFT)
    }

    fn fingers(&self) -> Vector3 {
        self.seat[1].unwrap_or(Vector3::BACK)
    }

    fn centre(&self) -> Vector3 {
        self.seat[2].unwrap_or(Vector3::ZERO)
    }

    fn size(&self) -> f64 {
        self.size.unwrap_or(1.0)
    }
}

/// The held grip, read once a tick.
struct Grip {
    of: Gd<Object>,
    /// The part held; none when it is gone or outside the tree.
    anchor: Option<Gd<Node3D>>,
    xf: Transform3D,
    grip: Vector3,
    support: Vector3,
    two: bool,
    kind: StringName,
}

impl Grip {
    fn read(of: Gd<Object>, k: &Keys) -> Self {
        let grip: Vector3 = read(&of, &k.grip_at);
        let support: Vector3 = read(&of, &k.support);
        let anchor =
            held::<Node3D>(&of, &k.anchor).filter(|a| a.is_inside_tree() && grip.is_finite());
        let xf = anchor
            .as_ref()
            .map_or(Transform3D::IDENTITY, |a| a.get_global_transform());
        let kind = read(&of, &k.kind);
        Self {
            two: support.is_finite(),
            of,
            anchor,
            xf,
            grip,
            support,
            kind,
        }
    }

    fn grip_world(&self) -> Vector3 {
        self.xf * self.grip
    }

    fn support_world(&self) -> Vector3 {
        self.xf * self.support
    }

    /// The axis a hand is laid along, world: its own when set, else the weapon's.
    fn axis(&self, own: &StringName, weapon: &StringName) -> Vector3 {
        let own: Vector3 = read(&self.of, own);
        let axis = if own.is_finite() {
            own
        } else {
            read(&self.of, weapon)
        };
        (self.xf.basis * axis).normalized_or_zero()
    }

    /// Forward and up of the firing (0) or the support hand (1).
    fn axes(&self, hand: usize, k: &Keys) -> [Vector3; 2] {
        if hand == 0 {
            [
                self.axis(&k.grip_forward, &k.forward),
                self.axis(&k.grip_up, &k.up),
            ]
        } else {
            [
                self.axis(&k.support_forward, &k.forward),
                self.axis(&k.support_up, &k.up),
            ]
        }
    }

    /// The held part's box, measured by the grip once when the host set none.
    fn bounds(&self, k: &Keys) -> Aabb {
        let bounds: Aabb = read(&self.of, &k.bounds);
        if bounds.has_volume() || read(&self.of, &k.measured) {
            return bounds;
        }
        bind::bounds(&self.of, bounds)
    }
}

/// What this tick holds and which arms it shows.
#[derive(Clone, Copy)]
struct Hold {
    holding: bool,
    two: bool,
    unarmed: bool,
    runs_left: bool,
    left_hidden: bool,
}

/// The node, its names and this tick's readings.
struct Tick {
    node: Gd<Node3D>,
    k: Rc<Keys>,
    grip: Option<Grip>,
    hold: Hold,
    camera: Option<Gd<Camera3D>>,
    lens: f64,
    /// The firing and support rows while the real hands are on the grip.
    rows: Option<[Row; 2]>,
}

impl Tick {
    fn new(node: Gd<Node3D>, k: Rc<Keys>) -> Self {
        let grip = held::<Object>(&node, &k.grip).map(|g| Grip::read(g, &k));
        let holding = grip.is_some() && !read::<bool>(&node, &k.downed);
        let two = grip.as_ref().is_some_and(|g| g.two);
        let idle: bool = read(&node, &k.show_idle_left_arm);
        let fists = grip.as_ref().is_some_and(|g| g.kind == k.fists);
        let unarmed = holding && !two && fists && read::<bool>(&node, &k.unarmed_guard);
        let run: f64 = read(&node, &k.run);
        let runs_left = !unarmed && run.is_finite() && run > 0.0 && grip.is_some() && !two && !idle;
        let left_hidden = !unarmed && holding && !idle && !two && !runs_left;
        let camera = if node.is_inside_tree() {
            node.get_viewport().and_then(|v| v.get_camera_3d())
        } else {
            None
        };
        let hold = Hold {
            holding,
            two,
            unarmed,
            runs_left,
            left_hidden,
        };
        let mut tick = Self {
            node,
            k,
            grip,
            hold,
            camera,
            lens: 1.0,
            rows: None,
        };
        tick.lens = tick.find_lens();
        if tick.holds_grip() && tick.on(&tick.k.real_hands) && tick.hands().len() == 2 {
            tick.rows = tick.grip.as_ref().map(|g| tick.hand_rows(g));
        }
        tick
    }

    fn real(&self, name: &StringName) -> f64 {
        read(&self.node, name)
    }

    fn on(&self, name: &StringName) -> bool {
        read(&self.node, name)
    }

    fn vec(&self, name: &StringName) -> Vector3 {
        read(&self.node, name)
    }

    fn set(&mut self, name: &StringName, value: impl ToGodot) {
        write(&mut self.node, name, value);
    }

    fn hands(&self) -> Vec<Gd<Node3D>> {
        self.node
            .get(&self.k.hands)
            .try_to::<AnyArray>()
            .map(|list| {
                list.iter_shared()
                    .filter_map(|h| h.try_to::<Gd<Node3D>>().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The weapon is held and its part can be reached for.
    fn holds_grip(&self) -> bool {
        self.hold.holding && self.grip.as_ref().is_some_and(|g| g.anchor.is_some())
    }

    /// The part of an easing over `swap_ease` seconds one tick covers.
    fn ease_step(&self, delta: f64) -> f64 {
        let ease = self.real(&self.k.swap_ease);
        if ease > 0.0 { delta / ease } else { 1.0 }
    }

    fn find_lens(&self) -> f64 {
        let hands = self.real(&self.k.hands_fov);
        let Some(camera) = self
            .camera
            .as_ref()
            .filter(|_| hands > 0.0 && self.on(&self.k.detail_on))
        else {
            return 1.0;
        };
        let fov = f64::from(camera.get_fov());
        let scale = if hands <= 1.0 || hands >= 179.0 || fov <= 1.0 || fov >= 179.0 {
            1.0
        } else {
            (fov.to_radians() * 0.5).tan() / (hands.to_radians() * 0.5).tan()
        };
        scale / self.real(&self.k.lens_neutral)
    }

    /// The firing and support hands' rows for the held kind, its throw, bolt and cycle blended in.
    fn hand_rows(&self, grip: &Grip) -> [Row; 2] {
        let k = &self.k;
        let poses: VarDictionary = read(&self.node, &k.hand_poses);
        let entry = |kind: &StringName| {
            poses
                .get(kind)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
        };
        let part = |of: &Option<VarDictionary>, name: &StringName| {
            let row = of.as_ref()?.get(name)?.try_to::<VarDictionary>().ok()?;
            Some(Row::read(&row, k))
        };
        let rifle = entry(&k.rifle);
        let own = entry(&grip.kind).or_else(|| rifle.clone());
        let mut firing = part(&own, &k.firing)
            .or_else(|| part(&rifle, &k.firing))
            .unwrap_or_default();
        let throw = self.real(&k.throw_grip);
        if grip.kind == k.knife && throw > 0.0 {
            let pinch = part(&entry(&k.knife_throw), &k.firing).unwrap_or_default();
            firing = firing.blend(pinch, throw.clamp(0.0, 1.0));
        }
        let mut support = part(&own, &k.support).unwrap_or_default();
        let named: StringName = read(&grip.of, &k.support_kind);
        if !named.is_empty()
            && let Some(row) = part(&entry(&named), &k.support)
        {
            support = row;
        }
        if !support.any && grip.two {
            support = part(&rifle, &k.support).unwrap_or_default();
        }
        let cycle = self.real(&k.cycle_grip);
        if cycle > 0.0 && grip.two && support.any {
            // Only the digits close to the pinch: the hand keeps the support grip's own orientation and place.
            let pinch = part(&entry(&k.knife_throw), &k.firing).unwrap_or_default();
            support = support.blend(support.pinched(&pinch), cycle.clamp(0.0, 1.0));
        }
        let bolt = self.real(&k.bolt_grip);
        if bolt > 0.0 && firing.any {
            // The firing hand on a turn-bolt's knob: wrapped round a grip that is not there it drew as a fist.
            let pinch = part(&entry(&k.bolt_knob), &k.firing).unwrap_or_default();
            let mut to = firing.pinched(&pinch);
            to.size = pinch.size.or(firing.size);
            firing = firing.blend(to, bolt.clamp(0.0, 1.0));
        }
        [firing, if grip.two { support } else { Row::default() }]
    }

    /// Starts an ease when this tick is a cut and the last one drew the arms.
    fn swap_begin(&mut self) {
        let k = self.k.clone();
        let (hid, holds) = (self.hold.left_hidden, self.hold.holding);
        let cut =
            self.on(&k.swap_cut) || hid != self.on(&k.swap_hid) || holds != self.on(&k.swap_held);
        self.set(&k.swap_cut, false);
        self.set(&k.swap_hid, hid);
        self.set(&k.swap_held, holds);
        let frame: i64 = read(&self.node, &k.swap_frame);
        let ease = self.real(&k.swap_ease);
        if frame < 0 || Engine::singleton().get_process_frames() as i64 - frame > 2 {
            // Nothing was drawn to fold from: the first frame is already where it goes.
            self.set(&k.fold, if hid { 1.0 } else { 0.0 });
            self.set(&k.swap_left, 0.0);
        } else if cut && ease > 0.0 {
            self.set(&k.swap_left, ease);
            let near: PackedFloat32Array = read(&self.node, &k.swap_near);
            self.set(&k.swap_start, near);
        }
    }

    fn advance_sway(&mut self, arms: &mut Gd<Node3D>, speed: f64, delta: f64) {
        let k = self.k.clone();
        let run = (speed / 6.0).clamp(0.0, 1.0);
        let tau = std::f64::consts::TAU;
        let phase = self.real(&k.phase) + delta * (tau * 0.25 + run * tau * 2.0);
        self.set(&k.phase, phase);
        let sway = if self.hold.holding {
            GSSimViewArms::sway(
                phase,
                run,
                self.real(&k.breath_amplitude),
                self.real(&k.bob_amplitude),
            )
        } else {
            Vector3::ZERO
        };
        self.set(&k.sway, sway);
        if self.on(&k.fitted) {
            arms.set_position(self.vec(&k.base) + sway * 0.5);
        }
    }

    /// The drawn bones' scales: the forearm's girth, the mitts' fingers, and the figure bones that stay hidden.
    fn scale_bones(
        &mut self,
        skeleton: &mut Gd<Skeleton3D>,
        mesh: Option<&Gd<MeshInstance3D>>,
        delta: f64,
    ) {
        let k = self.k.clone();
        if held::<Skeleton3D>(&self.node, &k.scaled_skeleton).as_ref() != Some(skeleton) {
            self.set(&k.scaled_skeleton, skeleton.clone());
            self.set(&k.scaled_bones, false);
            self.set(&k.mitt_sent, f64::NAN);
            self.set(&k.left_sent, Vector4::new(f32::NAN, 0.0, 0.0, 0.0));
        }
        if !self.on(&k.scaled_bones) {
            self.set(&k.scaled_bones, true);
            for bone in ints(&self.node, &k.bones) {
                skeleton.set_bone_pose_scale(bone, Vector3::ONE * HIDDEN);
            }
        }
        let holding = self.hold.holding;
        let to = if holding {
            self.real(&k.forearm_scale).clamp(0.2, 1.5)
        } else {
            1.0
        };
        let fore = move_toward(self.real(&k.fore), to, FORE_RATE * delta);
        self.set(&k.fore, fore);
        let real = self.rows.is_some();
        let mitt = if real {
            f64::from(HIDDEN)
        } else {
            (if holding {
                self.real(&k.hand_scale)
            } else {
                1.0
            }) / fore
        };
        if mitt != self.real(&k.mitt_sent) {
            self.set(&k.mitt_sent, mitt);
            for bone in ints(&self.node, &k.fingers) {
                skeleton.set_bone_pose_scale(bone, Vector3::ONE * mitt as f32);
            }
            if let Some(mesh) = mesh.filter(|_| self.on(&k.detail_on)) {
                let from = if real { self.real(&k.palm_x) } else { 0.0 };
                mesh.clone()
                    .set_instance_shader_parameter(&k.palm_from, &from.to_variant());
            }
        }
        let hide = if self.hold.left_hidden { 1.0 } else { 0.0 };
        let fold = move_toward(self.real(&k.fold), hide, self.ease_step(delta));
        self.set(&k.fold, fold);
        self.scale_left(skeleton, mesh, fore, fold);
    }

    /// The left arm folded away or drawn, with its forearm's girth on a two-handed hold.
    fn scale_left(
        &mut self,
        skeleton: &mut Gd<Skeleton3D>,
        mesh: Option<&Gd<MeshInstance3D>>,
        fore: f64,
        fold: f64,
    ) {
        let k = self.k.clone();
        let hide = self.hold.left_hidden;
        let both = self.hold.holding && self.hold.two;
        let girth = self.real(&k.support_forearm_girth);
        let girth = if both && girth.is_finite() {
            girth.clamp(0.2, 1.0)
        } else {
            1.0
        };
        let one = held::<godot::classes::Mesh>(&self.node, &k.one_arm_mesh);
        let swap = one.is_some() && mesh.is_some();
        if let (Some(one), Some(mesh)) = (one, mesh) {
            let drawn = if hide && fold >= 1.0 {
                Some(one)
            } else {
                held::<godot::classes::Mesh>(&self.node, &k.two_arm_mesh)
            };
            if mesh.get_mesh() != drawn {
                mesh.clone().set_mesh(drawn.as_ref());
            }
        }
        if held::<Skeleton3D>(&self.node, &k.arm_skeleton).as_ref() != Some(skeleton) {
            self.set(&k.arm_skeleton, skeleton.clone());
            let left: Array<i64> = ["Shoulder.L", "UpperArm.L", "LowerArm.L"]
                .iter()
                .map(|name| i64::from(skeleton.find_bone(*name)))
                .collect();
            self.set(&k.arm_left, left);
            self.set(&k.arm_upper_r, skeleton.find_bone("UpperArm.R"));
            self.set(&k.arm_lower_r, skeleton.find_bone("LowerArm.R"));
        }
        let fold = smooth(fold);
        let parts = f32::from(u8::from(hide) + 2 * u8::from(swap) + 4 * u8::from(both));
        let sent = Vector4::new(fore as f32, parts, girth as f32, fold as f32);
        if sent == read::<Vector4>(&self.node, &k.left_sent) {
            return;
        }
        self.set(&k.left_sent, sent);
        for (n, bone) in ints(&self.node, &k.arm_left).into_iter().enumerate() {
            if bone < 0 {
                continue;
            }
            let mut size = match n {
                1 => Vector3::ONE * fore as f32,
                2 if both => Vector3::new(girth as f32, 1.0, girth as f32),
                _ => Vector3::ONE,
            };
            // The one-arm mesh has no left shoulder to fold.
            if !(swap && n == 0) && fold > 0.0 {
                size = size.lerp(Vector3::ONE * HIDDEN, fold as f32);
            }
            skeleton.set_bone_pose_scale(bone, size);
        }
        let upper: i32 = read(&self.node, &k.arm_upper_r);
        let lower: i32 = read(&self.node, &k.arm_lower_r);
        if upper >= 0 {
            skeleton.set_bone_pose_scale(upper, Vector3::ONE * fore as f32);
        }
        if lower >= 0 {
            skeleton.set_bone_pose_scale(lower, Vector3::ONE);
        }
    }

    /// Eases the trunk to its clip's mean pose while a weapon is held.
    fn trunk(
        &mut self,
        rig: &Gd<GSSimViewArms>,
        figure: &Gd<Node3D>,
        skeleton: &Gd<Skeleton3D>,
        delta: f64,
    ) {
        let k = self.k.clone();
        let to = if self.hold.holding { 1.0 } else { 0.0 };
        let hold = move_toward(self.real(&k.trunk_hold), to, self.ease_step(delta));
        self.set(&k.trunk_hold, hold);
        if hold <= 0.0 {
            return;
        }
        if held::<Skeleton3D>(&self.node, &k.trunk_skeleton).as_ref() != Some(skeleton)
            || self.node.get(&k.trunk_clip) != figure.get(&k.clip)
        {
            bind::trunk(&mut self.node, skeleton, figure);
        }
        rig.clone().bind_mut().trunk_hold(skeleton.clone(), hold);
    }

    /// Puts the hands on the grip: aims, then the one pass that leans, reaches and bends both arms.
    fn reach(
        &mut self,
        rig: &Gd<GSSimViewArms>,
        figure: &Gd<Node3D>,
        skeleton: &Gd<Skeleton3D>,
        mesh: Option<&Gd<MeshInstance3D>>,
        delta: f64,
    ) {
        let k = self.k.clone();
        if !self.holds_grip() {
            if self.on(&k.pass_moved) {
                rig.clone().bind_mut().reach_release(skeleton.clone());
                self.set(&k.pass_moved, false);
                for name in [
                    &k.reach_extended_right,
                    &k.reach_extended_left,
                    &k.hand_gap_right,
                    &k.hand_gap_left,
                    &k.arm_depth_right,
                    &k.arm_depth_left,
                ] {
                    self.set(name, 0.0);
                }
            }
            return;
        }
        if ints(&self.node, &k.right).is_empty() {
            bind::reach(&mut self.node, skeleton, figure);
        }
        let bones: PackedInt32Array = read(&self.node, &k.pass_bones);
        if bones.len() != 6 {
            return;
        }
        let Some(aimed) = self.aim(rig, delta) else {
            return;
        };
        let left_on = !self.hold.left_hidden && !ints(&self.node, &k.left).is_empty();
        self.pass(rig, figure, skeleton, mesh, bones, aimed, left_on, delta);
    }

    /// The right wrist's target and the support wrist's; the free left's is kept for the pass.
    fn aim(&mut self, rig: &Gd<GSSimViewArms>, delta: f64) -> Option<[Vector3; 2]> {
        let k = self.k.clone();
        let Hold {
            two,
            unarmed,
            runs_left,
            ..
        } = self.hold;
        self.set(&k.free_left, Vector3::splat(f32::INFINITY));
        let grip = self.grip.as_ref()?;
        let mut flags = if two { AIM_TWO } else { 0 };
        flags |= if unarmed { AIM_UNARMED } else { 0 };
        flags |= if runs_left { AIM_FREE } else { 0 };
        let mut points = [Vector3::ZERO; 17];
        points[0] = grip.grip_world();
        points[1] = if two {
            grip.support_world()
        } else {
            Vector3::ZERO
        };
        let mut sizes = [1.0; 2];
        if let Some(rows) = &self.rows {
            flags |= AIM_REAL;
            for hand in 0..if two { 2 } else { 1 } {
                let at = 2 + 5 * hand;
                let row = &rows[hand];
                let [forward, up] = grip.axes(hand, &k);
                points[at..at + 5].copy_from_slice(&[
                    forward,
                    up,
                    row.palm(),
                    row.fingers(),
                    row.centre(),
                ]);
                sizes[hand] = row.size();
            }
        } else {
            points[6] = self.vec(&k.palm_offset);
        }
        points[12] = self.vec(&k.sway);
        let guarded = held::<Object>(&self.node, &k.unarmed_grip).is_some_and(|g| g == grip.of);
        points[13] = if guarded {
            self.vec(&k.unarmed_rest)
        } else {
            Vector3::splat(f32::INFINITY)
        };
        points[14] = self.vec(&k.unarmed_pump);
        points[15] = self.vec(&k.run_left);
        points[16] = self.vec(&k.run_left_pump);
        let numbers = [
            self.life_size(),
            sizes[0],
            sizes[1],
            self.real(&k.hand_min_depth),
            self.real(&k.unarmed_follow_rate),
            delta,
            self.real(&k.run),
            self.real(&k.run_phase),
        ];
        let of = grip.of.clone();
        let view = self.node.get_global_transform();
        let aimed = rig.bind().aim_hands(
            view,
            PackedVector3Array::from(&points[..]),
            PackedFloat64Array::from(&numbers[..]),
            flags,
        );
        let aimed = aimed.as_slice();
        let wrists: Array<Vector3> = array![aimed[0], aimed[1]];
        self.set(&k.wrists, wrists);
        if unarmed {
            self.set(&k.unarmed_grip, of);
            self.set(&k.unarmed_left, aimed[3]);
            self.set(&k.unarmed_rest, aimed[4]);
        } else {
            self.set(&k.free_left, aimed[3]);
        }
        Some([aimed[2], aimed[1]])
    }

    /// Where each wrist goes on `grip`: [firing, support], NOWHERE for what there is not. The tick's own
    /// maths (`aim_hands`) on a grip that need not be the held one.
    fn targets(&self, grip: &Grip) -> [Vector3; 2] {
        let k = &self.k;
        let view = pxf(&self.node.get_global_transform());
        let mut wrists = [NOWHERE; 2];
        let count = if grip.two { 2 } else { 1 };
        let at = [grip.grip_world(), grip.support_world()];
        if self.on(&k.real_hands) && self.hands().len() == 2 {
            let rows = self.hand_rows(grip);
            let s = self.life_size() * scale_y(&view);
            for hand in 0..count {
                let [forward, up] = grip.axes(hand, k);
                let row = &rows[hand];
                wrists[hand] = wrist(
                    v3(at[hand]),
                    &hold(&[forward, up, row.palm(), row.fingers()]),
                    v3(row.centre()),
                    s,
                    row.size(),
                    hand == 1,
                );
            }
        } else {
            let palm = v3(self.vec(&k.palm_offset));
            for hand in 0..count {
                wrists[hand] = mitt_wrist(v3(at[hand]), &view, palm, hand == 1);
            }
        }
        kept_deep(&mut wrists, &view, self.real(&k.hand_min_depth));
        wrists.map(engine_v)
    }

    /// A real hand's drawn size against the figure's.
    fn life_size(&self) -> f64 {
        let k = &self.k;
        self.real(&k.held_scale) * self.real(&k.hand_size) * self.real(&k.hand_scale) / 0.5
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        rig: &Gd<GSSimViewArms>,
        figure: &Gd<Node3D>,
        skeleton: &Gd<Skeleton3D>,
        mesh: Option<&Gd<MeshInstance3D>>,
        bones: PackedInt32Array,
        [right, support]: [Vector3; 2],
        left_on: bool,
        delta: f64,
    ) {
        let k = self.k.clone();
        let Some(grip) = &self.grip else {
            return;
        };
        let two = self.hold.two;
        let free = self.hold.unarmed || self.hold.runs_left;
        let max_lean = self.real(&k.max_lean);
        let mut flags = 0;
        for (on, flag) in [
            (self.on(&k.extend_reach), PASS_EXTEND),
            (self.on(&k.hold_clear_turn), PASS_HOLD),
            (two, PASS_TWO),
            (max_lean > 0.0 && self.on(&k.fitted), PASS_LEAN),
            (free, PASS_FREE),
            (self.camera.is_some(), PASS_EYE),
            (left_on, PASS_LEFT),
        ] {
            flags |= if on { flag } else { 0 };
        }
        let mut bounds = if self.on(&k.keep_arms_clear) {
            grip.bounds(&k)
        } else {
            Aabb::default()
        };
        let boxed = bounds.has_volume();
        bounds = if boxed {
            bounds.grow(self.real(&k.arm_radius) as f32)
        } else {
            Aabb::default()
        };
        let points = [
            right,
            support,
            if two {
                right + (support - grip.support_world())
            } else {
                right
            },
            match (left_on && free, self.hold.unarmed) {
                (true, true) => self.vec(&k.unarmed_left),
                (true, false) => self.vec(&k.free_left),
                _ => self.vec(&k.base) + LEFT_REST,
            },
            self.vec(&k.leaned),
            self.vec(&k.elbow_pole),
            self.vec(&k.support_elbow_pole),
            self.vec(&k.last_pole_right),
            self.vec(&k.last_pole_left),
            bounds.position,
            bounds.size,
        ];
        let scale = self.real(&k.extend_scale);
        let extend = self.real(&k.reach_extend_max);
        let edge = self
            .camera
            .as_ref()
            .map_or(0.0, |c| (f64::from(c.get_fov()).to_radians() * 0.5).tan());
        let numbers = [
            max_lean,
            self.real(&k.lean_shoulder_ahead),
            LEAN_RATE * delta,
            if extend > 0.0 { extend * scale } else { -1.0 },
            self.real(&k.reach_forearm_max),
            self.lens,
            edge,
            SHOULDER_HIDE_MARGIN * scale,
            self.real(&k.cut_past_shoulder),
            scale,
            self.real(&k.turn_right),
            self.real(&k.pole_speed_right),
            self.real(&k.turn_left),
            self.real(&k.pole_speed_left),
        ];
        let eye = self.camera.as_ref().map_or(Transform3D::IDENTITY, |c| {
            c.get_global_transform().affine_inverse()
        });
        let anchor = if boxed {
            grip.xf
        } else {
            Transform3D::IDENTITY
        };
        let view = self.node.get_global_transform();
        let out = rig.clone().bind_mut().reach_pass(
            skeleton.clone(),
            figure.clone(),
            mesh.cloned(),
            bones,
            view,
            eye,
            anchor,
            PackedVector3Array::from(&points[..]),
            PackedFloat64Array::from(&numbers[..]),
            flags,
        );
        if out.len() != 3 {
            return;
        }
        self.take_pass(&out.at(0).try_to().unwrap_or_default());
        if self.on(&k.debug_pose) {
            static ARMS: crate::stock::Stock =
                crate::stock::Stock::new("gs_player_view_arms.gd", &["_draw_pass"]);
            if ARMS.own(&self.node) == 0 {
                debug::draw(self, skeleton, figure, right, two, left_on);
                return;
            }
            let args = [
                skeleton.to_variant(),
                figure.to_variant(),
                right.to_variant(),
                two.to_variant(),
                left_on.to_variant(),
            ];
            self.node.call(&k.draw_pass, &args);
        }
    }

    /// Writes one pass's answer back: the lean, and each arm's readings and state.
    fn take_pass(&mut self, state: &PackedFloat64Array) {
        let s = state.as_slice();
        if s.len() < 23 {
            return;
        }
        let k = self.k.clone();
        let at = |i: usize| Vector3::new(s[i] as f32, s[i + 1] as f32, s[i + 2] as f32);
        for (name, i) in [
            (&k.reach_extended_right, 3),
            (&k.turn_right, 4),
            (&k.arm_depth_right, 5),
            (&k.pole_speed_right, 9),
            (&k.hand_gap_right, 10),
            (&k.reach_extended_left, 11),
            (&k.turn_left, 12),
            (&k.arm_depth_left, 13),
            (&k.pole_speed_left, 17),
            (&k.hand_gap_left, 18),
        ] {
            self.set(name, s[i]);
        }
        self.set(&k.leaned, at(0));
        self.set(&k.last_pole_right, at(6));
        self.set(&k.last_pole_left, at(14));
        self.set(&k.pass_left, at(19));
        self.set(&k.pass_moved, s[22] > 0.0);
    }

    /// Eases the arm bones from the last tick's pose to this one's while a swap runs, then keeps this tick's pose.
    fn swap_blend(&mut self, rig: &Gd<GSSimViewArms>, skeleton: &Gd<Skeleton3D>, delta: f64) {
        let k = self.k.clone();
        let ease = self.real(&k.swap_ease);
        if ease <= 0.0 {
            self.set(&k.swap_frame, -1);
            self.set(&k.swap_left, 0.0);
            return;
        }
        if held::<Skeleton3D>(&self.node, &k.swap_skeleton).as_ref() != Some(skeleton) {
            self.set(&k.swap_skeleton, skeleton.clone());
            let mut bones = PackedInt32Array::new();
            for side in ["R", "L"] {
                for part in LIMB {
                    let bone = skeleton.find_bone(&format!("{part}.{side}"));
                    if bone >= 0 {
                        bones.push(bone);
                    }
                }
            }
            self.set(&k.swap_bones, bones);
            self.set(&k.swap_wrists, Vector2i::new(-2, -2));
            self.set(&k.swap_frame, -1);
            self.set(&k.swap_left, 0.0);
        }
        let wrist = |name: &StringName| ints(&self.node, name).get(2).copied().unwrap_or(-1);
        let wrists = Vector2i::new(wrist(&k.right), wrist(&k.left));
        if wrists != read::<Vector2i>(&self.node, &k.swap_wrists) {
            self.set(&k.swap_wrists, wrists);
            let bones: PackedInt32Array = read(&self.node, &k.swap_bones);
            rig.clone().bind_mut().swap_set(bones, wrists.x, wrists.y);
        }
        let place = skeleton.get_global_transform();
        let eye = self.node.get_global_position();
        let mut left = self.real(&k.swap_left);
        if left > 0.0 && read::<i64>(&self.node, &k.swap_frame) >= 0 {
            left = (left - delta).max(0.0);
            self.set(&k.swap_left, left);
            let start: PackedFloat32Array = read(&self.node, &k.swap_start);
            let start = start.as_slice();
            let far = f32::INFINITY;
            let starts = Vector2::new(
                *start.first().unwrap_or(&far),
                *start.get(1).unwrap_or(&far),
            );
            let folded = self.real(&k.fold) > 0.0;
            rig.clone().bind_mut().swap_ease(
                skeleton.clone(),
                place,
                eye,
                smooth(1.0 - left / ease),
                starts,
                folded,
            );
        }
        let near = rig
            .clone()
            .bind_mut()
            .swap_keep(skeleton.clone(), place, eye);
        self.set(
            &k.swap_near,
            PackedFloat32Array::from(&[near.x, near.y][..]),
        );
        self.set(
            &k.swap_frame,
            Engine::singleton().get_process_frames() as i64,
        );
    }

    /// Seats the real hands on the solved wrists and bends their fingers; hides them when they are not on the grip.
    fn place_hands(
        &mut self,
        rig: &Gd<GSSimViewArms>,
        skeleton: Option<&Gd<Skeleton3D>>,
        delta: f64,
    ) {
        let k = self.k.clone();
        let mut hands = self.hands();
        if hands.len() != 2 {
            return;
        }
        let right = ints(&self.node, &k.right);
        let left = ints(&self.node, &k.left);
        let fold = self.real(&k.fold);
        let seated = skeleton.filter(|_| self.rows.is_some() && right.len() >= 3);
        let left_on = seated.is_some() && left.len() >= 3 && (!self.hold.left_hidden || fold < 1.0);
        hands[0].set_visible(seated.is_some());
        hands[1].set_visible(left_on);
        let (Some(skeleton), Some(mut rows), Some(grip)) = (seated, self.rows, self.grip.as_ref())
        else {
            return;
        };
        let view = self.node.get_global_transform();
        let mut axes = [grip.axes(0, &k), [Vector3::FORWARD, Vector3::UP]];
        if left_on && !rows[1].any {
            // A free left is the fists' right hand, mirrored.
            let poses: VarDictionary = read(&self.node, &k.hand_poses);
            let fists = poses
                .get(&k.fists)
                .and_then(|v| v.try_to::<VarDictionary>().ok());
            let firing = fists
                .and_then(|f| f.get(&k.firing))
                .and_then(|v| v.try_to::<VarDictionary>().ok());
            let mut row = firing.map(|f| Row::read(&f, &k)).unwrap_or_default();
            for part in row.seat[..2].iter_mut().flatten() {
                part.x = -part.x;
            }
            rows[1] = row;
            axes[1] = [view.basis * Vector3::FORWARD, view.basis * Vector3::UP];
        } else if left_on {
            axes[1] = grip.axes(1, &k);
        }
        let mut points = [Vector3::ZERO; 8];
        for hand in 0..if left_on { 2 } else { 1 } {
            let [forward, up] = axes[hand];
            points[4 * hand..4 * hand + 4].copy_from_slice(&[
                forward,
                up,
                rows[hand].palm(),
                rows[hand].fingers(),
            ]);
        }
        let numbers = [
            self.life_size(),
            rows[0].size(),
            rows[1].size(),
            fold,
            self.real(&k.cycle_grip),
            self.real(&k.hand_max_life),
        ];
        let over = rig.clone().bind_mut().seat_hands(
            skeleton.clone(),
            Some(hands[0].clone()),
            left_on.then(|| hands[1].clone()),
            view,
            Vector2i::new(right[2], if left_on { left[2] } else { -1 }),
            PackedVector3Array::from(&points[..]),
            PackedFloat64Array::from(&numbers[..]),
        );
        let rate = self.real(&k.finger_rate);
        let rate = if rate <= 0.0 {
            1.0
        } else {
            1.0 - (-rate * delta).exp()
        };
        for (hand, row) in hands
            .iter_mut()
            .zip(&rows)
            .take(if left_on { 2 } else { 1 })
        {
            bend(hand, row, rate, &k);
        }
        self.report_size(over);
    }

    /// Lets the script say it once when a hand had to be drawn smaller than its row asks, or no longer has to.
    fn report_size(&mut self, over: f64) {
        let k = self.k.clone();
        if (over > 0.0) != self.on(&k.hand_too_big) {
            let most = self.real(&k.hand_life).max(over);
            self.set(&k.hand_life, most);
            static ARMS: crate::stock::Stock =
                crate::stock::Stock::new("gs_player_view_arms.gd", &["_report_size"]);
            if ARMS.extends(&self.node) && ARMS.own(&self.node) == 0 {
                self.set(&k.hand_too_big, over > 0.0);
                self.set(&k.hand_life, 0.0);
            } else {
                self.node.call(&k.report_size, &[(over > 0.0).to_variant()]);
            }
        } else {
            self.set(&k.hand_life, 0.0);
        }
    }

    /// Hands the draw depth, the eye and the lens to the arms' and the real hands' material when one changed.
    fn draw_depth(&mut self, mesh: Option<&Gd<MeshInstance3D>>) {
        let k = self.k.clone();
        if !self.on(&k.detail_on) || !self.node.is_inside_tree() {
            return;
        }
        let depth = if self.camera.is_some() && self.hold.holding {
            self.real(&k.draw_depth)
        } else {
            1.0
        };
        let eye = self
            .camera
            .as_ref()
            .map_or(Vector3::ZERO, |c| c.get_global_position());
        let sent = Vector4::new(depth as f32, eye.x, eye.y, eye.z);
        if sent == read::<Vector4>(&self.node, &k.depth_sent)
            && self.lens == self.real(&k.lens_sent)
        {
            return;
        }
        self.set(&k.depth_sent, sent);
        self.set(&k.lens_sent, self.lens);
        let hands = self.hands();
        let drawn = hands
            .iter()
            .filter_map(|hand| held::<MeshInstance3D>(hand, &k.hand_mesh));
        for mut mesh in mesh.cloned().into_iter().chain(drawn) {
            mesh.set_instance_shader_parameter(&k.depth_param, &depth.to_variant());
            mesh.set_instance_shader_parameter(&k.eye_param, &eye.to_variant());
            mesh.set_instance_shader_parameter(&k.lens_param, &self.lens.to_variant());
        }
    }
}

/// Bends one real hand's fingers toward its row.
fn bend(hand: &mut Gd<Node3D>, row: &Row, rate: f64, k: &Keys) {
    if held::<Skeleton3D>(hand, &k.hand_skeleton).is_none() {
        crate::view_hand::build::build(hand);
    }
    let (Some(skeleton), Some(mut native)) = (
        held::<Skeleton3D>(hand, &k.hand_skeleton),
        held::<GSSimViewHand>(hand, &k.hand_native),
    ) else {
        return;
    };
    let [thumb, index, middle, ring, pinky] = row.digits.map(Option::unwrap_or_default);
    let right: bool = read(hand, &k.hand_right);
    let spread = row.spread.unwrap_or(0.0);
    native.bind_mut().pose(
        skeleton, thumb, index, middle, ring, pinky, spread, rate, right,
    );
}

#[godot_api(secondary)]
impl GSSimViewArms {
    /// `GSPlayerViewArms.wrist_targets` (tools and tests): the wrists' targets on `grip`.
    #[func]
    fn wrist_targets(arms: Gd<Node3D>, grip: Gd<Object>) -> PackedVector3Array {
        crate::calls::hit("GSSimViewArms.wrist_targets");
        let k = KEYS.with(Rc::clone);
        let grip = Grip::read(grip, &k);
        PackedVector3Array::from(Tick::new(arms, k).targets(&grip))
    }

    /// `GSPlayerViewArms.hand_error`: metres from each wrist to its target on `grip`, the worst of the
    /// two; -1 when the arms are not shown on that grip.
    #[func]
    fn hand_error(arms: Gd<Node3D>, grip: Option<Gd<Object>>) -> f64 {
        crate::calls::hit("GSSimViewArms.hand_error");
        let k = KEYS.with(Rc::clone);
        let (Some(grip), true) = (grip, read::<bool>(&arms, &k.shown)) else {
            return -1.0;
        };
        let grip = Grip::read(grip, &k);
        let Some(mut figure) = held::<Node3D>(&arms, &k.arms) else {
            return -1.0;
        };
        if grip.anchor.is_none() || !figure.has_method(&k.skeleton) {
            return -1.0;
        }
        let Ok(skeleton) = figure.call(&k.skeleton, &[]).try_to::<Gd<Skeleton3D>>() else {
            return -1.0;
        };
        let targets = Tick::new(arms, k).targets(&grip);
        let world = skeleton.get_global_transform();
        let mut worst = 0.0_f64;
        for (bone, target) in ["Middle1.R", "Middle1.L"]
            .into_iter()
            .zip(targets)
            .take(if grip.two { 2 } else { 1 })
        {
            let bone = skeleton.find_bone(bone);
            if bone < 0 {
                return -1.0;
            }
            let at = world * skeleton.get_bone_global_pose(bone).origin;
            worst = worst.max(f64::from(at.distance_to(target)));
        }
        worst
    }

    /// Poses the arms node `arms` for one tick of `delta` seconds at `speed` metres a second.
    #[func(gd_self)]
    fn tick(this: Gd<Self>, arms: Gd<Node3D>, speed: f64, delta: f64) {
        crate::calls::hit("GSSimViewArms.tick");
        let k = KEYS.with(Rc::clone);
        let node = arms;
        let Some(mut figure) = held::<Node3D>(&node, &k.arms) else {
            return;
        };
        if !read::<bool>(&node, &k.shown) || read::<i64>(&node, &k.build_stage) != 0 {
            return;
        }
        static FIGURE: crate::stock::Stock =
            crate::stock::Stock::new("gs_humanoid_figure.gd", &["animate", "skeleton", "mesh"]);
        let own = if FIGURE.extends(&figure) {
            FIGURE.own(&figure)
        } else {
            u32::MAX
        };
        let animated = figure.has_method(&k.animate);
        if animated {
            let holding =
                held::<Object>(&node, &k.grip).is_some() && !read::<bool>(&node, &k.downed);
            let pace = if holding { 0.0 } else { speed };
            #[cfg(feature = "figure")]
            if own & 1 == 0
                && let Ok(batch) = figure
                    .get("_batch_driver")
                    .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
            {
                crate::figure_batch::GSSimFigureBatch::animate(
                    batch,
                    varray![&figure].upcast_any_array(),
                    PackedFloat64Array::from(&[pace][..]),
                    PackedFloat64Array::from(&[delta][..]),
                    1,
                );
            } else {
                figure.call(&k.animate, &[pace.to_variant(), delta.to_variant()]);
            }
            #[cfg(not(feature = "figure"))]
            figure.call(&k.animate, &[pace.to_variant(), delta.to_variant()]);
        }
        let mut t = Tick::new(node, k.clone());
        t.swap_begin();
        let ticks = read::<i64>(&t.node, &k.ticks) + 1;
        t.set(&k.ticks, ticks);
        t.advance_sway(&mut figure, speed, delta);
        if !t.on(&k.fitted) && ticks >= FIT_TICKS && t.node.is_inside_tree() {
            bind::fit(&mut t.node);
        }
        // An arms node made by the host's own factory has no figure's skeleton to pose.
        let skeleton = if own & 2 == 0 {
            figure.get("_skeleton").try_to::<Gd<Skeleton3D>>().ok()
        } else if figure.has_method(&k.skeleton) {
            figure
                .call(&k.skeleton, &[])
                .try_to::<Gd<Skeleton3D>>()
                .ok()
        } else {
            None
        };
        let mesh = if own & 4 == 0 {
            figure.get("_mesh").try_to::<Gd<MeshInstance3D>>().ok()
        } else if figure.has_method(&k.mesh) {
            figure
                .call(&k.mesh, &[])
                .try_to::<Gd<MeshInstance3D>>()
                .ok()
        } else {
            None
        };
        t.set(&k.delta, delta);
        if let Some(mut skeleton) = skeleton.clone() {
            t.scale_bones(&mut skeleton, mesh.as_ref(), delta);
            t.trunk(&this, &figure, &skeleton, delta);
            t.reach(&this, &figure, &skeleton, mesh.as_ref(), delta);
            t.swap_blend(&this, &skeleton, delta);
        }
        t.place_hands(&this, skeleton.as_ref(), delta);
        t.draw_depth(mesh.as_ref());
        if t.on(&k.hide_until_fitted) {
            figure.set_visible(t.on(&k.fitted) && ticks > FIT_TICKS);
        }
    }
}

/// A rig is built once. Only a game replacing its step needs the script's tick.
pub(crate) fn pose(arms: &mut Gd<Node3D>, speed: f64, delta: f64) {
    static ARMS: crate::stock::Stock =
        crate::stock::Stock::new("gs_player_view_arms.gd", &["tick", "_native_arms"]);
    if !ARMS.extends(arms) || ARMS.own(arms) & 1 != 0 {
        arms.call("tick", &[speed.to_variant(), delta.to_variant()]);
        return;
    }
    if arms.get("_arms").is_nil()
        || !arms.get("shown").booleanize()
        || arms.get("_build_stage").try_to::<i64>().ok() != Some(0)
    {
        return;
    }
    if !arms.get("_reacher_tried").booleanize() {
        if ARMS.own(arms) & 2 != 0 {
            arms.call("_native_arms", &[]);
        } else {
            let pass = GSSimViewArms::new_gd().to_variant();
            arms.set("_reacher_tried", &true.to_variant());
            for field in ["_pass", "_poser", "_hander"] {
                arms.set(field, &pass);
            }
        }
    }
    if let Ok(pass) = arms.get("_pass").try_to::<Gd<GSSimViewArms>>() {
        GSSimViewArms::tick(pass, arms.clone(), speed, delta);
    }
}

/// Replacing a grip is a cut. Reusing that grip keeps the old solver's
/// pole velocities and avoids rebinding the reach every frame.
pub(crate) fn set_held(arms: &mut Gd<Node3D>, grip: Variant) {
    static ARMS: crate::stock::Stock =
        crate::stock::Stock::new("gs_player_view_arms.gd", &["set_held"]);
    if !ARMS.extends(arms) || ARMS.own(arms) != 0 {
        arms.call("set_held", &[grip]);
        return;
    }
    stock_grip(arms, grip);
}

fn stock_grip(arms: &mut Gd<Node3D>, grip: Variant) {
    if arms.get("_grip") == grip {
        return;
    }
    for key in ["_last_pole_right", "_last_pole_left"] {
        arms.set(key, &Vector3::ZERO.to_variant());
    }
    for key in [
        "_pole_speed_right",
        "_pole_speed_left",
        "_turn_right",
        "_turn_left",
    ] {
        arms.set(key, &0.0f64.to_variant());
    }
    arms.set("_swap_cut", &true.to_variant());
    arms.set("_grip", &grip);
    mode(arms);
}

pub(crate) fn mode(arms: &mut Gd<Node3D>) {
    static ARMS: crate::stock::Stock = crate::stock::Stock::new(
        "gs_player_view_arms.gd",
        &["_apply_mode", "_holding", "_show_when_fitted"],
    );
    if !ARMS.extends(arms) || ARMS.own(arms) & 1 != 0 {
        arms.call("_apply_mode", &[]);
        return;
    }
    stock_mode(arms);
}

fn stock_mode(arms: &mut Gd<Node3D>) {
    static ARMS: crate::stock::Stock = crate::stock::Stock::new(
        "gs_player_view_arms.gd",
        &["_apply_mode", "_holding", "_show_when_fitted"],
    );
    let was = arms.get("shown").booleanize();
    let downed = arms.get("_downed").booleanize();
    let grip = !arms.get("_grip").is_nil();
    let shown = downed || grip;
    arms.set("shown", &shown.to_variant());
    let Ok(mut figure) = arms.get("_arms").try_to::<Gd<Node3D>>() else {
        return;
    };
    let hide = arms.get("hide_until_fitted").booleanize();
    figure.set_visible(shown && !hide);
    let held = if ARMS.own(arms) & 2 != 0 {
        arms.call("_holding", &[]).booleanize()
    } else {
        grip && !downed
    };
    if !shown || !held {
        for item in arms
            .get("_hands")
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
        {
            if let Ok(mut hand) = item.try_to::<Gd<Node3D>>() {
                hand.set_visible(false);
            }
        }
    }
    static FIGURE: crate::stock::Stock =
        crate::stock::Stock::new("gs_humanoid_figure.gd", &["set_motion", "set_hold"]);
    let own = if FIGURE.extends(&figure) {
        FIGURE.own(&figure)
    } else {
        u32::MAX
    };
    let motion = vdict! {"downed" => downed, "propped" => false};
    if own & 1 == 0 {
        figure.set("_motion", &motion.to_variant());
        figure.set("downed", &downed.to_variant());
        for key in ["sprinting", "propped", "seated", "driving"] {
            figure.set(key, &false.to_variant());
        }
    } else if figure.has_method("set_motion") {
        figure.call("set_motion", vslice![motion]);
    }
    let kind = i64::from(grip && !downed);
    if own & 2 == 0 {
        figure.set("hold", &kind.to_variant());
    } else if figure.has_method("set_hold") {
        figure.call("set_hold", vslice![kind]);
    }
    if was != shown || held != arms.get("_was_holding").booleanize() {
        arms.set("_fitted", &false.to_variant());
        arms.set("_ticks", &0i64.to_variant());
    }
    if was != shown || grip || !arms.get("_right").call("is_empty", &[]).booleanize() {
        arms.get("_right").call("clear", &[]);
        arms.get("_left").call("clear", &[]);
        arms.set("_was_holding", &held.to_variant());
    }
    if ARMS.own(arms) & 4 != 0 {
        arms.call("_show_when_fitted", &[]);
    } else if hide {
        figure.set_visible(
            shown && arms.get("_fitted").booleanize() && arms.get("_ticks").to::<i64>() > FIT_TICKS,
        );
    }
}

#[godot_api(secondary)]
impl GSSimViewArms {
    #[func]
    fn set_grip(mut arms: Gd<Node3D>, grip: Variant) {
        crate::calls::hit("GSSimViewArms.set_grip");
        stock_grip(&mut arms, grip)
    }
    #[func]
    fn apply_mode(mut arms: Gd<Node3D>) {
        crate::calls::hit("GSSimViewArms.apply_mode");
        stock_mode(&mut arms)
    }
}
