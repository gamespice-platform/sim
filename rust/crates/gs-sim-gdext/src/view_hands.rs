//! `GSSimViewHands`: where a frame puts a drawn weapon's hands (fc-weapons' `AwViewModel._place_hands`). It keeps
//! nothing: `drive` reads the view model's own fields and writes the answer back to them, its hands frame and its arms.

use godot::builtin::math::ApproxEq;
use godot::classes::{Camera3D, Object};
use godot::prelude::*;
use gs_sim_hold::magazine_hand::{Change, sample};
use gs_sim_hold::view_hands::{Input, flag, number, point, stow_weight, stowed};
use gs_sim_hold::{keys_from_rows, sample_field};
use gs_sim_math::{Vec3, Xform};

use crate::names::{alive, names, read, write};
use crate::world_hold::{gt, gv, v3, xf};

names!(HandNames {
    art = "_art",
    seq = "_seq",
    pose = "_pose",
    arms = "_arms",
    weapon = "_weapon",
    holder = "_holder",
    aim_node = "_aim_node",
    animated = "_animated",
    hands_frame = "_hands_frame",
    aim_fraction = "_aim_fraction",
    reload_fraction = "_reload_fraction",
    cycle_t = "_cycle_t",
    cycle_wait = "_cycle_wait",
    cycle_len = "_cycle_len",
    cycle_lift = "_cycle_lift",
    cycle_shift = "_cycle_shift",
    cycle_grip = "_cycle_grip",
    arms_cycle_grip = "_arms_cycle_grip",
    has_well = "_has_well",
    feeds = "_feeds",
    well = "_well",
    feed_rows = "_feed_rows",
    generic = "_generic_reload",
    out_dir,
    away,
    length,
    line_up,
    line_up_at,
    marks,
    own_samplers = "_own_samplers",
    stow_w = "_stow_w",
    fore_lift = "_fore_lift",
    keep_eased = "_keep_eased",
    grip_at = "_grip_at",
    fore_at = "_fore_at",
    hands_carry = "_hands_carry",
    hands_anchor = "_hands_anchor",
    fore_aimed_at = "_fore_aimed_at",
    grip_axis = "_grip_axis",
    fore_axis = "_fore_axis",
    fore_flank = "_fore_flank",
    grip_radius = "_grip_radius",
    fore_radius = "_fore_radius",
    bolt_fwd = "_bolt_fwd",
    bolt_up = "_bolt_up",
    bolt_w = "_bolt_w",
    support_screen_margin,
    hands_scale,
    hands_min_distance,
    hands_min_depth,
    // The art's row.
    bolt_lift,
    cycle_style,
    cycle_at,
    bolt_axis,
    bolt_hand_turn,
    hand_axis,
    model_forward,
    hands_life,
    world_scale,
    art_pose = "pose",
    model_path,
    style,
    // The pose's.
    run_shown = "_run_shown",
    aim = "_aim",
    bob_distance = "_bob_distance",
    tunables,
    bob_per_metre,
    kick_carry,
    windup_fraction,
    // The arms'.
    run,
    run_phase,
    arms_pinch = "cycle_grip",
    bolt_grip,
    throw_grip,
    support_free,
    // The hooks and the signal.
    support_hand = "_support_hand",
    left_hand,
    right_offset,
    handle_reach,
    hands_reached,
});

thread_local! {
    static NAMES: HandNames = HandNames::default();
}

/// Where a reload sequence's answer keeps the left hand, the right hand's offset and the reach for the handle
/// (`aw_reload_native.gd`).
const LEFT: usize = 0;
const RIGHT: usize = 3;
const REACH: usize = 8;

/// A view model's fields as one frame's input.
struct Frame {
    flags: i64,
    numbers: [f64; number::COUNT],
    points: [Vec3; point::COUNT],
    view: Xform,
    animated: Xform,
    aim: Xform,
    holder: Xform,
    weapon: Xform,
    weapon_global: Xform,
    carry: Xform,
}

impl Frame {
    fn input(&self) -> Input<'_> {
        Input {
            flags: self.flags,
            numbers: &self.numbers,
            points: &self.points,
            view: self.view,
            animated: self.animated,
            aim: self.aim,
            holder: self.holder,
            weapon: self.weapon,
            weapon_global: self.weapon_global,
            carry: self.carry,
        }
    }
}

fn local(node: Option<&Gd<Node3D>>) -> Xform {
    xf(node.map_or(Transform3D::IDENTITY, |n| n.get_transform()))
}

/// The reload sequence playing, or `None` between reloads and for a gun without one.
fn playing(view: &Gd<Node3D>, k: &HandNames) -> Option<Gd<Object>> {
    let f: f64 = read(view, &k.reload_fraction);
    alive::<Object>(view, &k.seq).filter(|_| f > 0.0 && f < 1.0)
}

/// How far below the well the generic magazine change grabs, metres.
const GENERIC_GRAB: f64 = 0.035;

/// The support hand through a reload without a sequence: along a hand-fed gun's keys, or changing a magazine on the view
/// model's `_generic_reload` timings, from and back to `at`. `at` outside such a reload.
fn magazine_hand(view: &Gd<Node3D>, k: &HandNames, at: Vector3) -> Vector3 {
    let f: f64 = read(view, &k.reload_fraction);
    if !(f > 0.0 && f < 1.0) || !read::<bool>(view, &k.has_well) {
        return at;
    }
    if read::<bool>(view, &k.feeds) {
        let rows: PackedFloat64Array = read(view, &k.feed_rows);
        return gv(sample_field(&keys_from_rows(rows.as_slice()), f, false));
    }
    let Some(generic) = alive::<Object>(view, &k.generic) else {
        return at;
    };
    let marks: PackedFloat32Array = read(&generic, &k.marks);
    let Some(marks) = marks.as_slice().first_chunk::<6>() else {
        return at;
    };
    let length: f64 = read(&generic, &k.length);
    let well: Vector3 = read(view, &k.well);
    let change = Change {
        well: v3(well + Vector3::UP * (length * 0.55 - GENERIC_GRAB) as f32),
        out_dir: v3(read(&generic, &k.out_dir)),
        away: v3(read(&generic, &k.away)),
        length,
        line_up: read(&generic, &k.line_up),
        line_up_at: read(&generic, &k.line_up_at),
        marks: marks.map(f64::from),
    };
    gv(sample(&change, f, v3(at)).hand)
}

/// The left hand, the right hand's offset and the reach for the handle at `f`; a sequence script that overrides a sampler
/// is asked for each.
fn sampled(seq: &mut Gd<Object>, f: f64, k: &HandNames) -> (Vector3, Vector3, f64) {
    if read::<bool>(seq, &k.own_samplers) {
        let at = [f.to_variant()];
        return (
            seq.call(&k.left_hand, &at).try_to().unwrap_or_default(),
            seq.call(&k.right_offset, &at).try_to().unwrap_or_default(),
            seq.call(&k.handle_reach, &at).try_to().unwrap_or_default(),
        );
    }
    let row = crate::reload_seq::sample(seq, f);
    let n = |i: usize| row[i];
    let v = |i: usize| Vector3::new(n(i) as f32, n(i + 1) as f32, n(i + 2) as f32);
    (v(LEFT), v(RIGHT), n(REACH))
}

/// The view's fields but for what a reload or a script hook says of the hands, which `drive` adds.
fn gather(view: &Gd<Node3D>, art: &Gd<Object>, k: &HandNames) -> Frame {
    let bolt_lift: f64 = read(art, &k.bolt_lift);
    let cycle_style: StringName = read(art, &k.cycle_style);
    let cycle_at: Vector3 = read(art, &k.cycle_at);
    let weapon = alive::<Node3D>(view, &k.weapon);
    let animated = alive::<Node3D>(view, &k.animated);
    let works = bolt_lift != 0.0
        && cycle_style == "bolt"
        && f64::from(cycle_at.length_squared()) > 0.000001;
    let mut flags = 0;
    let mut set = |on: bool, bit: i64| {
        if on {
            flags |= bit;
        }
    };
    set(works, flag::GRIP_WORKS_BOLT);
    set(cycle_style == "slide", flag::SLIDE);
    set(weapon.is_some(), flag::WEAPON);
    set(
        read::<StringName>(art, &k.art_pose) == "pistol",
        flag::SIDEARM,
    );
    let under = alive::<Node3D>(view, &k.arms)
        .and_then(|arms| arms.get_parent())
        .is_some_and(|parent| {
            animated
                .as_ref()
                .is_some_and(|a| a.instance_id() == parent.instance_id())
        });
    set(under, flag::ARMS_UNDER);

    let mut numbers = [0.0; number::COUNT];
    for (at, name) in [
        (number::AIM, &k.aim_fraction),
        (number::RELOAD, &k.reload_fraction),
        (number::CYCLE_T, &k.cycle_t),
        (number::CYCLE_WAIT, &k.cycle_wait),
        (number::CYCLE_LEN, &k.cycle_len),
        (number::CYCLE_LIFT, &k.cycle_lift),
        (number::STOW, &k.stow_w),
        (number::SCREEN_MARGIN, &k.support_screen_margin),
        (number::FORE_LIFT, &k.fore_lift),
        (number::HANDS_SCALE, &k.hands_scale),
        (number::MIN_DISTANCE, &k.hands_min_distance),
        (number::MIN_DEPTH, &k.hands_min_depth),
        (number::KEEP_EASED, &k.keep_eased),
        (number::CYCLE_GRIP, &k.cycle_grip),
    ] {
        numbers[at] = read(view, name);
    }
    numbers[number::BOLT_LIFT] = bolt_lift;
    numbers[number::FOV] = view
        .get_parent()
        .and_then(|parent| parent.try_cast::<Camera3D>().ok())
        .map_or(0.0, |camera| f64::from(camera.get_fov()));
    let life: f64 = read(art, &k.hands_life);
    numbers[number::LIFE] = if life > 0.0 {
        life
    } else {
        read(art, &k.world_scale)
    };
    numbers[number::DELTA] = view.get_process_delta_time();

    let mut points = [v3(Vector3::ZERO); point::COUNT];
    for (at, name) in [
        (point::GRIP, &k.grip_at),
        (point::FORE, &k.fore_at),
        (point::FORE_AIMED, &k.fore_aimed_at),
        (point::CYCLE_SHIFT, &k.cycle_shift),
        (point::GRIP_AXIS, &k.grip_axis),
        (point::FORE_AXIS, &k.fore_axis),
    ] {
        points[at] = v3(read(view, name));
    }
    let flank: Vector2 = read(view, &k.fore_flank);
    points[point::FLANK] = v3(Vector3::new(flank.x, flank.y, 0.0));
    points[point::CYCLE_AT] = v3(cycle_at);
    points[point::BOLT_AXIS] = v3(read(art, &k.bolt_axis));
    points[point::BOLT_TURN] = v3(read(art, &k.bolt_hand_turn));
    let hand_axis: Vector3 = read(art, &k.hand_axis);
    points[point::HAND_AXIS] = v3(if f64::from(hand_axis.length()) > 0.001 {
        hand_axis
    } else {
        read(art, &k.model_forward)
    });

    let weapon_global = weapon
        .as_ref()
        .filter(|w| works && w.is_inside_tree())
        .map_or(Transform3D::IDENTITY, |w| w.get_global_transform());
    Frame {
        flags,
        numbers,
        points,
        view: xf(view.get_transform()),
        animated: local(animated.as_ref()),
        aim: local(alive(view, &k.aim_node).as_ref()),
        holder: local(alive(view, &k.holder).as_ref()),
        weapon: local(weapon.as_ref()),
        weapon_global: xf(weapon_global),
        carry: xf(Transform3D::IDENTITY),
    }
}

/// How recoil moved the hands of `view` this frame, world space (`AwViewModel.hands_kick`): the carry taken at its
/// hands anchor, identity without one.
pub(crate) fn kick(view: &Gd<Node3D>) -> Transform3D {
    NAMES.with(|k| {
        let carry: Transform3D = read(view, &k.hands_carry);
        let Some(anchor) = alive::<Node3D>(view, &k.hands_anchor) else {
            return Transform3D::IDENTITY;
        };
        if carry.approx_eq(&Transform3D::IDENTITY) {
            return Transform3D::IDENTITY;
        }
        let at = anchor.get_global_transform();
        if at.basis.determinant() == 0.0 {
            return Transform3D::IDENTITY;
        }
        at * carry * at.affine_inverse()
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewHands {}

#[godot_api]
impl GSSimViewHands {
    /// Places both hands of `view` (an `AwViewModel`) for this frame: its hands frame and arms are moved, its bolt hand's
    /// turn, pinch and near limit kept, `hands_reached` told. Its `_support_hand` is asked only when `_own_support` says a
    /// subclass has its own.
    #[func]
    fn drive(&self, view: Gd<Node3D>) {
        crate::calls::hit("GSSimViewHands.drive");
        NAMES.with(|k| drive(view, k));
    }

    /// Where `view`'s support hand is, at rest, through a bolt's or pump's cycle or in a sequenced reload; what the view
    /// model's `_support_hand` starts from.
    #[func]
    fn support(&self, view: Gd<Node3D>) -> Vector3 {
        crate::calls::hit("GSSimViewHands.support");
        NAMES.with(|k| stock_support(&view, k))
    }

    /// Fifteen values: grip, fore, their axes in the animated node's space, the same four in the arms' space, the hands
    /// frame's transform and the arms' (null when unused), the bolt hand's forward and up, `cycle_grip`, `bolt_w` and
    /// `keep_eased`. The layouts are `gs_sim_hold::view_hands`'s `flag`, `number` and `point`; empty when one is short.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        flags: i64,
        numbers: PackedFloat64Array,
        points: PackedVector3Array,
        view: Transform3D,
        animated: Transform3D,
        aim: Transform3D,
        holder: Transform3D,
        weapon: Transform3D,
        weapon_global: Transform3D,
        carry: Transform3D,
    ) -> VarArray {
        crate::calls::hit("GSSimViewHands.place");
        let Some(numbers) = numbers.as_slice().first_chunk::<{ number::COUNT }>() else {
            return VarArray::new();
        };
        let Some(points) = points.as_slice().first_chunk::<{ point::COUNT }>() else {
            return VarArray::new();
        };
        let placed = Input {
            flags,
            numbers,
            points: &points.map(v3),
            view: xf(view),
            animated: xf(animated),
            aim: xf(aim),
            holder: xf(holder),
            weapon: xf(weapon),
            weapon_global: xf(weapon_global),
            carry: xf(carry),
        }
        .place();
        let (hands, reach) = (placed.hands, placed.reach);
        let transform = |x: Option<_>| x.map_or(Variant::nil(), |x| gt(x).to_variant());
        [
            gv(hands.grip).to_variant(),
            gv(hands.fore).to_variant(),
            gv(hands.grip_axis).to_variant(),
            gv(hands.fore_axis).to_variant(),
            gv(reach.grip).to_variant(),
            gv(reach.fore).to_variant(),
            gv(reach.grip_axis).to_variant(),
            gv(reach.fore_axis).to_variant(),
            transform(placed.frame),
            transform(placed.arms),
            gv(placed.bolt_forward).to_variant(),
            gv(placed.bolt_up).to_variant(),
            placed.cycle_grip.to_variant(),
            placed.bolt_w.to_variant(),
            placed.keep_eased.to_variant(),
        ]
        .into_iter()
        .collect()
    }

    /// [`kick`] of `view`.
    #[func(rename = kick)]
    fn kick_of(&self, view: Gd<Node3D>) -> Transform3D {
        crate::calls::hit("GSSimViewHands.kick");
        kick(&view)
    }

    /// How much of the common stow a gun `deploy` of the way up shows.
    #[func]
    fn stow_weight(&self, deploy: f64) -> f64 {
        crate::calls::hit("GSSimViewHands.stow_weight");
        stow_weight(deploy)
    }

    /// The animated node's transform `w` of the way to the common stow, `below` being the aim, holder and model under it.
    #[func]
    fn stowed(&self, animated: Transform3D, below: Transform3D, w: f64) -> Transform3D {
        crate::calls::hit("GSSimViewHands.stowed");
        gt(stowed(&xf(animated), &xf(below), w))
    }
}

static VIEW: crate::stock::Stock = crate::stock::Stock::new("aw_view_model.gd", &["_support_hand"]);
static POSE: crate::stock::Stock =
    crate::stock::Stock::new("aw_weapon_pose.gd", &["windup_fraction", "kick_carry"]);

pub(crate) fn place_hands(view: Gd<Node3D>) {
    NAMES.with(|k| drive(view, k));
}

pub(crate) fn support(view: &mut Gd<Node3D>) -> Vector3 {
    if VIEW.own(view) != 0 {
        return view.call("_support_hand", &[]).try_to().unwrap_or_default();
    }
    NAMES.with(|k| stock_support(view, k))
}

fn drive(mut view: Gd<Node3D>, k: &HandNames) {
    let Some(art) = alive::<Object>(&view, &k.art) else {
        return;
    };
    if alive::<Node3D>(&view, &k.aim_node).is_none() {
        return;
    }
    let mut frame = gather(&view, &art, k);
    let reload = frame.numbers[number::RELOAD];
    let reloading = reload > 0.0 && reload < 1.0;
    let has_well: bool = read(&view, &k.has_well);
    let own = VIEW.own(&view) != 0;
    let mut sequence = playing(&view, k);
    let in_sequence = sequence.is_some();
    let mut support = None;
    if let Some(seq) = sequence.as_mut() {
        frame.flags |= flag::IN_SEQUENCE;
        if read::<StringName>(seq, &k.style) == "bolt" {
            frame.flags |= flag::BOLT_SEQUENCE;
        }
        let (left, right, reach) = sampled(seq, reload, k);
        support = Some(left);
        frame.points[point::RIGHT_OFFSET] = v3(right);
        frame.numbers[number::HANDLE_REACH] = reach;
    }
    let cycles = frame.numbers[number::CYCLE_T] >= 0.0
        && frame.flags & (flag::SLIDE | flag::GRIP_WORKS_BOLT) == 0;
    if own {
        support = Some(view.call(&k.support_hand, &[]).try_to().unwrap_or_default());
    } else if !in_sequence && !cycles && has_well && reloading {
        let at = gv(frame.input().support().0);
        support = Some(magazine_hand(&view, k, at));
    }
    if let Some(at) = support {
        frame.flags |= flag::SUPPORT_GIVEN;
        frame.points[point::SUPPORT] = v3(at);
    }
    let pose = alive::<Object>(&view, &k.pose);
    let carry = pose.clone().map_or(Transform3D::IDENTITY, |mut pose| {
        if POSE.own(&pose) & 2 != 0 {
            pose.call(&k.kick_carry, &[]).try_to().unwrap_or_default()
        } else {
            crate::pose_frame::kick_carry(pose)
        }
    });
    frame.carry = xf(carry);
    let placed = frame.input().place();

    write(&mut view, &k.bolt_fwd, gv(placed.bolt_forward));
    write(&mut view, &k.bolt_up, gv(placed.bolt_up));
    write(&mut view, &k.cycle_grip, placed.cycle_grip);
    write(&mut view, &k.bolt_w, placed.bolt_w);
    write(&mut view, &k.keep_eased, placed.keep_eased);
    let mut anchor = alive::<Node3D>(&view, &k.animated);
    if let Some(at) = placed.frame
        && let Some(mut node) = alive::<Node3D>(&view, &k.hands_frame)
    {
        node.set_transform(gt(at));
        anchor = Some(node);
    }
    write(&mut view, &k.hands_carry, carry);
    write(&mut view, &k.hands_anchor, anchor.to_variant());
    static ART: crate::stock::Stock =
        crate::stock::Stock::new("aw_weapon_visual.gd", &["has_model"]);
    let has_model = if ART.own(&art) != 0 {
        art.clone()
            .call("has_model", &[])
            .try_to_relaxed()
            .unwrap_or(false)
    } else {
        !read::<GString>(&art, &k.model_path).is_empty()
    };
    let held = if has_model {
        read(&art, &k.art_pose)
    } else {
        StringName::from("fists")
    };
    view.emit_signal(
        &k.hands_reached,
        &[
            anchor.to_variant(),
            gv(placed.hands.grip).to_variant(),
            gv(placed.hands.fore).to_variant(),
            held.to_variant(),
        ],
    );

    let Some(mut arms) = alive::<Node3D>(&view, &k.arms) else {
        return;
    };
    if let Some(at) = placed.arms {
        arms.set_transform(gt(at));
    }
    if let Some(mut pose) = pose {
        let shown: f64 = read(&pose, &k.run_shown);
        let aim: f64 = read(&pose, &k.aim);
        let per_metre =
            alive::<Object>(&pose, &k.tunables).map_or(0.0, |t| read::<f64>(&t, &k.bob_per_metre));
        let distance: f64 = read(&pose, &k.bob_distance);
        write(&mut arms, &k.run, shown * (1.0 - aim));
        write(
            &mut arms,
            &k.run_phase,
            (distance * per_metre * 0.5).rem_euclid(1.0),
        );

        let throw = if POSE.own(&pose) & 1 != 0 {
            pose.call(&k.windup_fraction, &[])
        } else {
            let w = crate::game_frame::num(&pose, "_windup_w").clamp(0.0, 1.0);
            let fraction = crate::game_frame::num(&pose, "_windup_f").clamp(0.0, 1.0);
            let start = crate::game_frame::obj(&pose, "tunables")
                .map_or(0.0, |t| crate::game_frame::num(&t, "windup_start"));
            (w * w * (3.0 - 2.0 * w) * (start + (1.0 - start) * fraction)).to_variant()
        };
        write(&mut arms, &k.throw_grip, throw);
    }
    if read::<bool>(&view, &k.arms_cycle_grip) {
        let pinch = if frame.numbers[number::CYCLE_T] >= 0.0 {
            placed.cycle_grip
        } else {
            0.0
        };
        write(&mut arms, &k.arms_pinch, pinch);
        write(&mut arms, &k.bolt_grip, placed.bolt_w);
    }
    let free = in_sequence || (has_well && reloading && !read::<bool>(&view, &k.feeds));
    write(&mut arms, &k.support_free, free);
    let reach = placed.reach;
    crate::aw_reach::place(
        arms,
        gv(reach.grip),
        gv(reach.fore),
        held,
        gv(reach.grip_axis),
        gv(reach.fore_axis),
        read(&view, &k.grip_radius),
        read(&view, &k.fore_radius),
    );
}

fn stock_support(view: &Gd<Node3D>, k: &HandNames) -> Vector3 {
    if let Some(mut seq) = playing(view, k) {
        return sampled(&mut seq, read(view, &k.reload_fraction), k).0;
    }
    let Some(art) = alive::<Object>(view, &k.art) else {
        return read(view, &k.fore_at);
    };
    let frame = gather(view, &art, k);
    let at = gv(frame.input().support().0);
    let cycles = frame.numbers[number::CYCLE_T] >= 0.0
        && frame.flags & (flag::SLIDE | flag::GRIP_WORKS_BOLT) == 0;
    if cycles {
        return at;
    }
    magazine_hand(view, k, at)
}
