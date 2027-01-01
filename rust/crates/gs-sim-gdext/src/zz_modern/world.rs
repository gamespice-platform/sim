//! `GSSimModernWorld`: a carried modern weapon's whole frame in one call: its pose, the sling onto the back and off it,
//! the gun hand's grip meanwhile, the strap, a reload's magazine and the wait of a shot for the raised gun.

mod equip;

use godot::classes::{MeshInstance3D, Node, Node3D, RefCounted, Skeleton3D};
use godot::prelude::*;
use gs_sim_hold::pack_pose::smoothstep;

use super::{live, pose, strap, toward};
use crate::names::{held, names, read, write};

names!(WorldNames {
    pose,
    carry,
    height,
    style,
    explicit,
    aim,
    swap,
    reload,
    reloading,
    switching,
    support_grip,
    swap_grip,
    swap_turn,
    set_class,
    model = "_model",
    model_rest = "_model_rest",
    figure = "_figure",
    strap = "_strap",
    held_mag = "_held_mag",
    slings = "_slings",
    swivels = "_swivels",
    boxed = "_boxed",
    support_z = "_support_z",
    sling = "_sling",
    relax = "_relax",
    holding = "_holding",
    was_switching = "_was_switching",
    reload_clock = "_reload_clock",
    reload_seen = "_reload_seen",
    shot_wait = "_shot_wait",
});

thread_local! {
    static KEYS: WorldNames = WorldNames::default();
}

/// How far the carry must have raised the gun before a shot's flash and tracer show: from the low ready the muzzle points
/// at the floor, and a tracer from there would leave the barrel sideways. `ZzWorldModel.SHOT_RAISED_AT` is the same.
const SHOT_RAISED_AT: f64 = 0.85;
/// How fast (aim per second, on top of the body's own ease) a shot from the low ready snaps the gun up to fire.
const SHOT_RAISE_RATE: f64 = 2.5;
/// How far a carry's weapon-change stance must have gone before a gun with no sling leaves the hand, and back.
const STOWED_AT: f64 = 0.95;
// A carried long gun is slung on the back for a weapon change instead of vanishing from the hand: over the body's swap the
// gun hand lifts it muzzle-up in front of the gun-side shoulder (HAND_GRIP); then (OVER_SECONDS) it goes over that shoulder
// (a curve SWING of the height out past the hand) to the back, UP of the height up and OUT behind (on a backpack's face,
// not in it), the raise bringing it back the same way. It rides muzzle up over the gun-side shoulder, leaning TILT_DEG out
// from the head and side-on (the receiver's flat against the pack, ACROSS toward the gun side), with a strap from its
// swivels around the body. Lying flat, it went 25 cm into the bedroll; leaning toward the off shoulder it crossed behind
// the head (judged zz_m4 holster, f28/f64). A pistol is holstered, which is not drawn: it is hidden.
/// The off hand lets go from this much of the swap.
const SLING_FROM: f64 = 0.05;
const SLING_UP: f64 = 0.44;
/// 0.28 left the receiver and stock inside the pack with only the optic on its face (judged zz_m4 holster); side-on, 0.40
/// is the least that clears the bedroll; 0.43 still read as lying in it, the bedroll vanishing under it (r20).
const SLING_OUT: f64 = 0.47;
/// Toward the gun side, so the muzzle clears the head: 0.05 left it over the cap and the stock out left of the waist (r20).
const SLING_ACROSS: f64 = 0.14;
/// 35 deg at 0.5 up stood the muzzle beside the cap, read as over the head from the front (judged zz_m4 holster).
const SLING_TILT_DEG: f64 = 50.0;
/// 0.15 brought the barrel across the cheek mid-swing (judged zz_m4 r20 f14-16).
const SLING_SWING: f64 = 0.22;
/// The swing over the shoulder, after the hand has lifted the gun there: on the body's 0.35 s swap it took four frames,
/// read as a teleport both ways (judged zz_m4 r6 holster f24-28, f62-63).
const SLING_OVER_SECONDS: f64 = 0.45;
/// Off the back on a draw: quicker, so the watcher's draw ends near the first person's 0.4 s one (zz_m4 r7 holster D1).
const SLING_OFF_SECONDS: f64 = 0.25;
/// The gun hand's change of weapon: up to the strap at the front of the gun-side shoulder (a 1.8 m figure's frame, metres),
/// muzzle up. `ZzWorldModel.SLING_HAND_GRIP` and `SLING_HAND_TURN` start the carry's style there and say why.
const HAND_GRIP: Vector3 = Vector3::new(0.24, 0.80, -0.10);
const HAND_TURN: Vector3 = Vector3::new(70.0, -15.0, 0.0);
/// Once the gun is on the back the gun hand lets go of the strap and hangs by the side over RELAX_SECONDS, and is back at
/// the strap REACH_SECONDS into the draw: held at the strap the whole time, the empty hand stayed at the chin in a carry
/// pose round no gun (judged zz_m4 r6 holster D2).
const RELAXED_GRIP: Vector3 = Vector3::new(0.24, 0.56, -0.04);
const RELAXED_TURN: Vector3 = Vector3::new(-70.0, 0.0, 0.0);
const RELAX_SECONDS: f64 = 0.3;
const REACH_SECONDS: f64 = 0.12;
/// The body's reload hand path (`GSHumanoidCarryPose.RELOAD_PATH`), seconds.
const RELOAD_PATH: f64 = 1.1;
/// Where on that path the old magazine drops from the magwell, the hand takes the new one at the belt, and seats it.
const MAG_DROP_AT: f64 = 0.15;
const MAG_TAKEN_AT: f64 = 0.4;
const MAG_SEATED_AT: f64 = 0.72;
/// Where in the gun's own reload the magazine leaves and comes in (`ZzViewModel.RELOAD_OUT_AT`, `RELOAD_IN_AT`).
const RELOAD_OUT_AT: f64 = 0.28;
const RELOAD_IN_AT: f64 = 0.68;
/// The height of a figure that names none.
const HEIGHT: f64 = 1.8;
const NOWHERE: Vector3 = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

type World = Gd<Node3D>;
type Carry = Gd<Object>;

/// The slung gun's turn before its tilt: muzzle up (model -Z to the figure's +Y), sights to the off side (+Y to -X), its
/// flat against the back.
fn side_on() -> Basis {
    Basis::from_cols(
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(-1.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
    )
}

/// A rotation blend that keeps the basis's scale (the world model is scaled to the figure).
fn blend(a: Basis, b: Basis, w: f32) -> Basis {
    let turn = |b: Basis| b.orthonormalized().get_quaternion();
    Basis::from_quaternion(turn(a).slerp(turn(b), w))
        * Basis::from_scale(a.get_scale().lerp(b.get_scale(), w))
}

/// The way from `a` in the hand over the shoulder to `b` on the back, in the figure's frame.
fn swing(a: Vector3, b: Vector3, height: f64, u: f32) -> Vector3 {
    let side = Vector3::new(
        a.x.max(b.x) + (SLING_SWING * height) as f32,
        a.y.max(b.y),
        0.5 * (a.z + b.z),
    );
    a.lerp(side, u).lerp(side.lerp(b, u), u)
}

/// Whether the gun is wanted on the back: the carry's switch, or while the model holds that up, the replicated one.
fn asked_back(world: &World, carry: &Carry, k: &WorldNames) -> bool {
    if read(world, &k.holding) {
        read(world, &k.was_switching)
    } else {
        read(carry, &k.switching)
    }
}

/// The figure whose carry this is, found once.
fn carrier(world: &mut World, carry: &Carry, k: &WorldNames) -> Option<Gd<Node3D>> {
    if let Some(figure) = live::<Node3D>(world, &k.figure)
        && figure.is_ancestor_of(&*world)
    {
        return Some(figure);
    }
    let mut above = world.get_parent();
    while let Some(node) = above {
        above = node.get_parent();
        if let Ok(node) = node.try_cast::<Node3D>()
            && held::<Object>(&node, &k.carry).is_some_and(|c| c == *carry)
        {
            write(world, &k.figure, node.clone());
            return Some(node);
        }
    }
    write(world, &k.figure, Variant::nil());
    None
}

fn height_of(figure: &Gd<Node3D>, k: &WorldNames) -> f64 {
    figure
        .get(&k.height)
        .try_to_relaxed::<f64>()
        .unwrap_or(HEIGHT)
}

/// The swing over the shoulder: onto the back once the hand has the gun at the shoulder, off it once the hand is back at
/// the strap. A draw holds the carry's swap at the shoulder until the gun is in the hand again, or the hand came down to
/// the carry while the gun rose off the back by itself (judged zz_m4 r6 holster f62-66).
fn sling_step(world: &mut World, carry: &mut Carry, slung: bool, delta: f64, k: &WorldNames) {
    let mut sling = if slung {
        read::<f64>(world, &k.sling)
    } else {
        0.0
    };
    let back = asked_back(world, carry, k);
    if back && read::<f64>(carry, &k.swap) >= 1.0 {
        sling = toward(sling, 1.0, delta / SLING_OVER_SECONDS);
    } else if !back && read::<f64>(world, &k.relax) <= 0.0 {
        sling = toward(sling, 0.0, delta / SLING_OFF_SECONDS);
    }
    write(world, &k.sling, sling);
    if sling > 0.0 && !back {
        write(world, &k.holding, true);
        write(carry, &k.switching, true);
    } else if read(world, &k.holding) {
        write(world, &k.holding, false);
        let asked: bool = read(world, &k.was_switching);
        write(carry, &k.switching, asked);
    }
}

/// The gun hand's change-of-weapon grip: at the strap while the gun goes onto the back or comes off it, hanging by the side
/// while it is there. Rewrites the carry's style only while it moves.
fn relax_hand(world: &mut World, carry: &mut Carry, delta: f64, k: &WorldNames) {
    if !read::<bool>(carry, &k.explicit) || !read::<bool>(world, &k.slings) {
        return;
    }
    let Some(mut style) = held::<Object>(carry, &k.style) else {
        return;
    };
    let slung = asked_back(world, carry, k) && read::<f64>(world, &k.sling) >= 1.0;
    let (goal, seconds) = if slung {
        (1.0, RELAX_SECONDS)
    } else {
        (0.0, REACH_SECONDS)
    };
    let was = read::<f64>(world, &k.relax);
    let now = toward(was, goal, delta / seconds);
    if now == was {
        return;
    }
    write(world, &k.relax, now);
    let e = smoothstep(0.0, 1.0, now) as f32;
    write(&mut style, &k.swap_grip, HAND_GRIP.lerp(RELAXED_GRIP, e));
    write(&mut style, &k.swap_turn, HAND_TURN.lerp(RELAXED_TURN, e));
    #[cfg(feature = "figure")]
    if let Ok(mut native) = carry
        .clone()
        .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
    {
        native.bind_mut().set_class(style.to_variant());
        return;
    }
    carry.call(&k.set_class, &[style.to_variant()]);
}

/// The strap from the gun's swivels around the figure, in the hand as on the back: one that showed only while slung popped
/// in and out in a frame (judged zz_m4 r21 f14, f80). `slung` is how far the gun has gone over the shoulder.
fn place_strap(
    world: &mut World,
    model: &Gd<Node3D>,
    rest: Transform3D,
    figure: &Gd<Node3D>,
    slung: f64,
    k: &WorldNames,
) {
    let Some(mut strap) = live::<Node3D>(world, &k.strap) else {
        return;
    };
    let ends: PackedVector3Array = read(world, &k.swivels);
    let &[front, rear] = ends.as_slice() else {
        return;
    };
    let at = model.get_global_transform() * rest.affine_inverse();
    let height = height_of(figure, k);
    strap::place(
        &mut strap,
        figure.get_global_transform(),
        height,
        at * front,
        at * rear,
        slung,
    );
}

/// A switch seen from outside: a long gun goes onto the back and comes off it again; a gun with no sling, or one whose
/// figure is not found, is put away at the end of the body's lowering and taken out as the raise starts.
fn stow(
    world: &mut World,
    model: &mut Gd<Node3D>,
    carry: Option<&Carry>,
    figure: Option<&Gd<Node3D>>,
    k: &WorldNames,
) {
    let rest: Transform3D = read(world, &k.model_rest);
    let s = carry.map_or(0.0, |_| read::<f64>(world, &k.sling));
    let Some(figure) = figure.filter(|_| s > 0.0) else {
        model.set_transform(rest);
        let away = carry
            .is_some_and(|c| read::<bool>(c, &k.switching) && read::<f64>(c, &k.swap) >= STOWED_AT);
        model.set_visible(!away);
        match figure {
            Some(figure) if !away => place_strap(world, model, rest, figure, 0.0, k),
            _ => {
                if let Some(mut strap) = live::<Node3D>(world, &k.strap) {
                    strap.set_visible(false);
                }
            }
        }
        return;
    };
    model.set_visible(true);
    let h = height_of(figure, k);
    let on = figure.get_global_transform();
    let here = world.get_global_transform();
    let turn =
        Basis::from_axis_angle(Vector3::BACK, -SLING_TILT_DEG.to_radians() as f32) * side_on();
    let seat = Vector3::new(
        (SLING_ACROSS * h) as f32,
        (SLING_UP * h) as f32,
        (SLING_OUT * h) as f32,
    );
    let mut back = on * Transform3D::new(turn, seat);
    back.basis = back.basis.orthonormalized() * Basis::from_scale(here.basis.get_scale());
    let from = here * rest;
    let to = back * rest;
    // In the hand (which lifts it muzzle-up to the gun-side shoulder) for the whole swap, then over that shoulder onto the
    // back: moved on its own from the lowering's start, it rose beside the body in no hand while the hands stayed on the
    // chest (judged zz_m4 r6 holster D1).
    let mut at = from;
    let u = smoothstep(0.0, 1.0, s);
    if u > 0.0 {
        let into = on.affine_inverse();
        at.basis = blend(from.basis, to.basis, u as f32);
        at.origin = on * swing(into * from.origin, into * to.origin, h, u as f32);
    }
    model.set_global_transform(at);
    place_strap(world, model, rest, figure, u, k);
}

/// The figure's skeleton above the model (the hand mount hangs off it).
fn skeleton(world: &World) -> Option<Gd<Skeleton3D>> {
    let mut above: Option<Gd<Node>> = world.get_parent();
    while let Some(node) = above {
        above = node.get_parent();
        if let Ok(found) = node.try_cast::<Skeleton3D>() {
            return Some(found);
        }
    }
    None
}

/// Shows the held magazine at `at` (world space, oriented and scaled like the gun), or hides it.
fn hold_magazine(world: &mut World, at: Option<Vector3>, k: &WorldNames) {
    let mut magazine = live::<MeshInstance3D>(world, &k.held_mag);
    if at.is_some() && magazine.is_none() {
        let made = super::magazine::prop(
            world.get("_mag_size_hint").to(),
            world.get("_mag_look").try_to().ok(),
        );
        world.add_child(&made);
        write(world, &k.held_mag, made.clone());
        magazine = Some(made);
    }
    let Some(mut magazine) = magazine else {
        return;
    };
    magazine.set_visible(at.is_some());
    if let Some(at) = at {
        magazine.set_global_position(at);
    }
}

/// A carried reload seen from outside, on the body's hand-path clock: the old magazine drops from the magwell as the off
/// hand reaches it, a new one is in that hand from the belt back up to the magwell, and is gone once seated (the model's own
/// is there). False without a carry, a figure or a magazine to show: `watch_magazine` cues it instead.
fn carried_reload(
    world: &mut World,
    carry: Option<&Carry>,
    model: bool,
    delta: f64,
    k: &WorldNames,
) -> bool {
    let Some(carry) =
        carry.filter(|c| model && read::<bool>(*c, &k.reloading) && read::<bool>(world, &k.boxed))
    else {
        write(world, &k.reload_clock, -1.0);
        hold_magazine(world, None, k);
        return false;
    };
    let Some(skeleton) = skeleton(world) else {
        return false;
    };
    let before = read::<f64>(world, &k.reload_clock).max(0.0);
    let clock = before + delta;
    write(world, &k.reload_clock, clock);
    let (before, t) = (before / RELOAD_PATH, clock / RELOAD_PATH);
    if before < MAG_DROP_AT && t >= MAG_DROP_AT {
        magazine_cue(world, true, k);
    }
    let hand: Vector3 = read(carry, &k.support_grip);
    let at = ((MAG_TAKEN_AT..MAG_SEATED_AT).contains(&t) && hand.is_finite())
        .then(|| skeleton.get_global_transform() * hand);
    hold_magazine(world, at, k);
    true
}

/// The reload's magazine seen from outside: the old one leaves the magwell, the new one slides in.
fn magazine_cue(world: &mut World, drop_old: bool, k: &WorldNames) {
    let floor = if drop_old {
        held::<Object>(world, &k.carry)
            .and_then(|carry| carrier(world, &carry, k))
            .map_or(f64::NEG_INFINITY, |figure| {
                f64::from(figure.get_global_position().y)
            })
    } else {
        f64::NEG_INFINITY
    };
    super::magazine::cue(world, drop_old, floor);
}

fn watch_magazine(world: &mut World, now: f64, k: &WorldNames) {
    let seen = read::<f64>(world, &k.reload_seen);
    if now >= 0.0 && seen >= 0.0 {
        for (at, drop) in [(RELOAD_OUT_AT, true), (RELOAD_IN_AT, false)] {
            if seen < at && now >= at {
                magazine_cue(world, drop, k);
            }
        }
    }
    write(world, &k.reload_seen, now);
}

/// A shot from the low ready waits for the gun to come up before its flash and tracer show.
fn raise_for_shot(world: &mut World, carry: Option<&mut Carry>, delta: f64, k: &WorldNames) {
    let wait = read::<f64>(world, &k.shot_wait);
    if wait < 0.0 {
        return;
    }
    let wait = wait - delta;
    write(world, &k.shot_wait, wait);
    let raised = carry.is_none_or(|carry| {
        let aim = toward(read(carry, &k.aim), 1.0, delta * SHOT_RAISE_RATE);
        write(carry, &k.aim, aim);
        aim >= SHOT_RAISED_AT
    });
    if wait < 0.0 || raised {
        super::shot::remote_effects(world);
    }
}

fn step(world: &mut World, delta: f64, k: &WorldNames) {
    let Some(mut held_pose) = held::<RefCounted>(world, &k.pose) else {
        return;
    };
    pose::advance(&mut held_pose, delta, 0.0);
    // Keep the host's scale (ZzWeaponArt.third_person_scale): replacing the whole transform reset every world model to 1.0,
    // so no third-person size ever reached the screen (judged toy-sized, zz_m4).
    let off = pose::offset(&held_pose);
    let scale = world.get_scale();
    world.set_transform(Transform3D::new(
        off.basis * Basis::from_scale(scale),
        off.origin,
    ));

    let mut carry = held::<Object>(world, &k.carry);
    let mut model = live::<Node3D>(world, &k.model);
    if let Some(model) = &mut model {
        let mut figure = None;
        if let Some(carry) = &mut carry {
            if read::<bool>(world, &k.slings) {
                figure = carrier(world, carry, k);
            }
            sling_step(world, carry, figure.is_some(), delta, k);
            relax_hand(world, carry, delta, k);
        }
        stow(world, model, carry.as_ref(), figure.as_ref(), k);
    }
    if !carried_reload(world, carry.as_ref(), model.is_some(), delta, k) {
        watch_magazine(world, pose::reload(&held_pose), k);
    }
    raise_for_shot(world, carry.as_mut(), delta, k);
}

fn support_grip(world: &World, k: &WorldNames) -> Vector3 {
    let z = read::<f64>(world, &k.support_z);
    if z == 0.0 || !world.is_inside_tree() || live::<Node3D>(world, &k.model).is_none() {
        return NOWHERE;
    }
    // Reloading or slinging, the body's own hand path drives the off hand (to the magwell, the belt and back).
    if held::<Object>(world, &k.carry).is_some_and(|c| {
        read::<bool>(&c, &k.reloading)
            || read::<f64>(&c, &k.reload) > 0.0
            || read::<f64>(&c, &k.swap) >= SLING_FROM
    }) {
        return NOWHERE;
    }
    world.get_global_transform() * Vector3::new(-0.02, -0.03, z as f32)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimModernWorld {}

#[godot_api]
impl GSSimModernWorld {
    #[func]
    fn track(&self, outcome: Option<Gd<Object>>, tracker: Gd<Object>) {
        super::network::track(outcome, tracker);
    }
    #[func]
    fn apply_snapshot(world: Gd<Node3D>, source: Gd<Object>) {
        super::network::apply(world, source);
    }

    #[func]
    fn play_use(world: Gd<Node3D>) {
        let _entered = crate::stock::entered(&world, "play_use");
        super::shot::remote(world);
    }

    /// One frame of a `ZzWorldModel`.
    #[func]
    pub(super) fn step(mut world: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimModernWorld.step");
        KEYS.with(|k| step(&mut world, delta, k));
    }

    /// Where the off hand goes, in world space; Vector3.INF when the weapon wants none.
    #[func]
    fn support_grip(world: Gd<Node3D>) -> Vector3 {
        crate::calls::hit("GSSimModernWorld.support_grip");
        KEYS.with(|k| support_grip(&world, k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swing_starts_in_the_hand_and_ends_on_the_back() {
        let a = Vector3::new(0.24, 1.0, -0.2);
        let b = Vector3::new(0.25, 0.8, 0.85);
        assert_eq!(swing(a, b, 1.8, 0.0), a);
        assert!((swing(a, b, 1.8, 1.0) - b).length() < 1e-6);
        let half = swing(a, b, 1.8, 0.5);
        assert!(half.x > a.x.max(b.x) + 0.15);
    }
}
