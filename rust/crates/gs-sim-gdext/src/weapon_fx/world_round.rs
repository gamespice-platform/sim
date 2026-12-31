//! `GSSimWorldRound`: a launcher's reload as others see it. The support hand takes a round from the belt, carries it to the
//! mouth it loads by and pushes it in; the hand and the round share one point on every frame.
//!
//! The model keeps the state and builds the parts: `_ensure_round` is asked when no round is built for the gun in hand, and
//! `_set_seated` once, when a round has been pushed in.

use crate::figure_direct;
use crate::stock::Stock;
static ROUND: Stock = Stock::new(
    "aw_world_model_round.gd",
    &["_ensure_round", "_set_seated", "_mouths_of"],
);
use godot::classes::{Node3D, Object, Skeleton3D};
use godot::prelude::*;

use super::aim::smoothstep;
use super::reload_step::turn as turn_drum;
use crate::any_dict::element;
use crate::names::{alive, names, read, write};

names!(RoundNames {
    art = "_art",
    weapon = "_weapon",
    holder = "_holder",
    round = "_round",
    round_art = "_round_art",
    round_for = "_round_for",
    style = "_round_style",
    rounds = "_rounds",
    size = "_round_size",
    long = "_round_long",
    held_at = "_round_held_at",
    mouths = "_round_mouths",
    drum = "_round_drum",
    drum_rest = "_round_drum_rest",
    blend = "_reload_blend",
    time = "_reload_time",
    period = "_reload_period",
    reloading = "_reloading",
    support_local = "_support_local",
    support_sent = "_support_sent",
    seated_in = "_seated_in",
    two_art = "_two_art",
    person_grips = "_person_grips",
    arm = "_arm_skeleton",
    arm_bones = "_arm_bones",
    knuckle = "_knuckle",
    knuckle_of = "_knuckle_of",
    model_forward,
    reload,
    drum_row = "drum",
    ensure_round = "_ensure_round",
    set_seated = "_set_seated",
    muzzle_local = "_muzzle_native",
    set_support_grip,
});

thread_local! {
    static KEYS: RoundNames = RoundNames::default();
}

/// Shares of the cycle for a gun that takes one round: the hand is at the belt with it, has pushed it in, is back on the
/// fore-end. The model's own `ROUND_TO` is the second.
const ONE: [f64; 3] = [0.25, 0.7, 0.9];
/// The same for a gun that takes several: the first round's start, the last one's end, the hand home.
const SEVERAL: [f64; 3] = [0.08, 0.88, 0.97];
/// Shares of one round: up under its line, on the line behind the bore (the model's `ROUND_LINED`), pushed in; the rest is
/// the way back to the belt.
const UP: f64 = 0.42;
const LINED: f64 = 0.55;
const IN: f64 = 0.8;
/// A round lines up this far clear of the mouth (metres), and a rear loader's clear of the frame behind its tubes.
const CLEAR: f64 = 0.03;
const CLEAR_REAR: f64 = 0.155;
/// The hand comes to the mouth from this far under it (metres), so a round never crosses the gun.
const UNDER: f32 = 0.12;
/// How deep a muzzle loader's rocket sits in its tube (`ROCKET_INSET` of the reload sequence).
const INSET: f64 = 0.22;
/// Where the palm is from the wrist to the knuckle.
const PALM_SEAT: f32 = 0.7;
/// Degrees between two chambers of a drum.
const CHAMBER: f64 = 60.0;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Muzzle,
    Rear,
    Cylinder,
}

fn style_of(name: &StringName) -> Option<Style> {
    match name.to_string().as_str() {
        "rocket_muzzle" => Some(Style::Muzzle),
        "rear_tube" => Some(Style::Rear),
        "cylinder" => Some(Style::Cylinder),
        _ => None,
    }
}

fn shares(rounds: i64) -> [f64; 3] {
    if rounds == 1 { ONE } else { SEVERAL }
}

/// Which round is in hand at `f` and how far through its own share it is; `None` before the first.
fn share_at(rounds: i64, f: f64) -> Option<(i64, f64)> {
    let [from, to, _] = shares(rounds);
    if f < from {
        return None;
    }
    // The last round has no way back to the belt: the hand goes home from the mouth.
    let last = rounds as f64 - 1.0;
    let each = (to - from) / (last + IN);
    let i = ((f - from) / each).floor().min(last);
    Some((i as i64, ((f - from) / each - i).min(1.0)))
}

/// Where on the round the palm is `u` through its share, metres up the part from its base. It holds the middle, and slides to
/// the tail as it pushes a round into a tube, or the hand would follow it in.
fn held_up(style: Option<Style>, middle: f64, u: f64) -> f64 {
    if style == Some(Style::Muzzle) {
        middle
    } else {
        middle * (1.0 - smoothstep(LINED, IN, u))
    }
}

/// Chambers the drum has still to turn while a round is on its way.
fn chambers(rounds: i64, share: Option<(i64, f64)>) -> f64 {
    share.map_or(0.0, |(i, u)| {
        rounds as f64 - i as f64 - smoothstep(0.0, UP, u)
    })
}

/// How far into its reload a gun is: eased in by `blend`, `time` seconds on. `GSSimWorldAwake` has its own for the guns it
/// animates; else the model's.
#[derive(Clone, Copy)]
pub(crate) struct Clock {
    pub blend: f64,
    pub time: f64,
}

/// One frame of the round of `model`, whose reload is at `now`. The model is called, so no class may be bound here.
pub(crate) fn carry_at(model: &mut Gd<Node3D>, now: Clock) {
    KEYS.with(|k| carry(model, now, k));
}

/// The gun in hand as this frame has it.
struct Gun {
    weapon: Gd<Node3D>,
    holder: Transform3D,
    support: Vector3,
    style: Option<Style>,
    rounds: i64,
    blend: f64,
}

impl Gun {
    fn of(model: &Gd<Node3D>, k: &RoundNames) -> Option<Self> {
        Some(Self {
            weapon: alive(model, &k.weapon)?,
            holder: alive::<Node3D>(model, &k.holder)?.get_global_transform(),
            support: read(model, &k.support_local),
            style: style_of(&read(model, &k.style)),
            rounds: read::<i64>(model, &k.rounds).max(1),
            blend: read(model, &k.blend),
        })
    }

    /// Which way the muzzle looks, in the world.
    fn forward(&self, model: &Gd<Node3D>, k: &RoundNames) -> Vector3 {
        let forward = alive::<Object>(model, &k.art)
            .map_or(Vector3::FORWARD, |art| read(&art, &k.model_forward));
        (self.weapon.get_global_transform().basis * forward).normalized_or_zero()
    }

    /// The drawn size of a round's part, by the gun's own drawn size.
    fn scale(&self, model: &Gd<Node3D>, k: &RoundNames) -> f64 {
        let drawn = self.weapon.get_global_transform().basis.get_scale().abs();
        let mean = (f64::from(drawn.x) + f64::from(drawn.y) + f64::from(drawn.z)) / 3.0;
        mean.clamp(0.4, 1.6) * read::<f64>(model, &k.size)
    }

    /// Where round `i` goes into the gun, in the world: the bore's end for a muzzle loader, else the row's mouth of that tube.
    fn mouth(&self, model: &mut Gd<Node3D>, i: i64, k: &RoundNames) -> Vector3 {
        let at = self.weapon.get_global_transform();
        if self.style == Some(Style::Muzzle) {
            let local = model.get(&k.muzzle_local);
            return at * local.try_to::<Vector3>().unwrap_or_default();
        }
        let mouths: PackedVector3Array = read(model, &k.mouths);
        if mouths.is_empty() {
            return self.holder * self.support;
        }
        at * mouths[i.max(0) as usize % mouths.len()]
    }

    /// The support hand's point `f` of the way through the cycle: fore-end, then for each round the belt, up under its line,
    /// onto the line, straight in along the bore; then the fore-end.
    fn hand(&self, model: &mut Gd<Node3D>, f: f64, k: &RoundNames) -> Vector3 {
        let fore = self.holder * self.support;
        let belt = self.holder * (self.support * 0.45) + Vector3::DOWN * 0.28;
        let [from, to, back] = shares(self.rounds);
        let part = |a: f64, b: f64, x: f64| smoothstep(a, b, x) as f32;
        let at = match share_at(self.rounds, f) {
            None => fore.lerp(belt, part(0.0, from, f)),
            Some((i, u)) => {
                let muzzle = self.style == Some(Style::Muzzle);
                let forward = self.forward(model, k);
                let out = if muzzle { forward } else { -forward };
                let size = self.scale(model, k);
                let middle = read::<f64>(model, &k.held_at);
                let held = |u: f64| held_up(self.style, middle, u);
                let mouth = self.mouth(model, i, k);
                let home = if muzzle {
                    mouth + out * ((held(1.0) - INSET) * size) as f32
                } else {
                    mouth
                };
                let gun = f64::from(self.weapon.get_global_transform().basis.get_scale().x);
                let clear = gun
                    * if self.style == Some(Style::Rear) {
                        CLEAR_REAR
                    } else {
                        CLEAR
                    };
                let tail = if muzzle {
                    held(0.0)
                } else {
                    read::<f64>(model, &k.long) - held(0.0)
                };
                let lined = mouth + out * (clear + tail * size) as f32;
                let under = lined + Vector3::DOWN * UNDER;
                if u < UP {
                    belt.lerp(under, part(0.0, UP, u))
                } else if u < LINED {
                    under.lerp(lined, part(UP, LINED, u))
                } else if u < IN {
                    lined.lerp(home, part(LINED, IN, u))
                } else if i >= self.rounds - 1 {
                    home.lerp(fore, part(to, back, f))
                } else {
                    home.lerp(belt, part(IN, 1.0, u))
                }
            }
        };
        fore.lerp(at, part(0.0, 1.0, self.blend))
    }
}

/// How far through the reload the model is, or -1 outside one.
fn reload_at(model: &Gd<Node3D>, now: Clock, k: &RoundNames) -> f64 {
    let period = read::<f64>(model, &k.period);
    if now.blend <= 0.0 || period == 0.0 {
        return -1.0;
    }
    (now.time / period).rem_euclid(1.0)
}

/// `point` pulled back toward the gripping hand until an arm of `reach` metres from `shoulder` gets there.
fn within(point: Vector3, hand: Vector3, shoulder: Vector3, reach: f32) -> Vector3 {
    if !point.is_finite() || point.distance_to(shoulder) <= reach {
        return point;
    }
    if hand.distance_to(shoulder) > reach {
        // Even the gripping hand is out of reach (a heavy gun held far out): the nearest the arm gets, toward it.
        return shoulder + (hand - shoulder).normalized_or_zero() * reach;
    }
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..8 {
        let mid = (low + high) * 0.5;
        if point.lerp(hand, mid).distance_to(shoulder) > reach {
            low = mid;
        } else {
            high = mid;
        }
    }
    point.lerp(hand, high)
}

/// The support palm as the person's skeleton is posed now, in the world; `None` for a person with no such bones. The round is
/// drawn here, not at the point asked for: an arm still on its way there left the round in the air.
fn drawn_palm(model: &mut Gd<Node3D>, k: &RoundNames) -> Option<Vector3> {
    let arm = alive::<Skeleton3D>(model, &k.arm)?;
    let bones: PackedInt32Array = read(model, &k.arm_bones);
    let wrist = bones.get(1).filter(|&bone| bone >= 0)?;
    let known = alive::<Skeleton3D>(model, &k.knuckle_of).is_some_and(|of| of == arm);
    let knuckle = if known {
        read::<i64>(model, &k.knuckle) as i32
    } else {
        let first = arm.get_bone_children(wrist).get(0).unwrap_or(-1);
        write(model, &k.knuckle_of, arm.clone());
        write(model, &k.knuckle, i64::from(first));
        first
    };
    let mut at = arm.get_bone_global_pose(wrist).origin;
    if knuckle >= 0 {
        at = at.lerp(arm.get_bone_global_pose(knuckle).origin, PALM_SEAT);
    }
    Some(arm.get_global_transform() * at)
}

/// Turns the drum a chamber for each round, while its hand is on the way up; at rest outside a reload.
fn index_drum(model: &Gd<Node3D>, steps: f64, k: &RoundNames) {
    let (Some(mut drum), Some(art)) = (
        alive::<Node3D>(model, &k.drum),
        alive::<Object>(model, &k.art),
    ) else {
        return;
    };
    if let Some(row) = element(&art.get(&k.reload)).get(&k.drum_row) {
        turn_drum(
            &mut drum,
            read(model, &k.drum_rest),
            &element(&row),
            CHAMBER * steps,
        );
    }
}

/// Hides the round; whether it was drawn.
fn hide(model: &Gd<Node3D>, k: &RoundNames) -> bool {
    match alive::<Node3D>(model, &k.round) {
        Some(mut round) if round.is_visible() => {
            round.set_visible(false);
            true
        }
        _ => false,
    }
}

/// Whether the gun in hand is reloaded with a round the support hand carries to it.
fn carries(model: &mut Gd<Node3D>, k: &RoundNames) -> bool {
    let art = alive::<Object>(model, &k.art);
    if art.is_none() || alive::<Node3D>(model, &k.weapon).is_none() {
        return false;
    }
    if alive::<Object>(model, &k.round_for) == art {
        return style_of(&read(model, &k.style)).is_some();
    }
    model.get("_round_native").booleanize()
}

/// Builds the hand's round once for this art, with the mouths and the drum it loads into.
fn built(model: &mut Gd<Node3D>, k: &RoundNames) -> bool {
    let art = alive::<Object>(model, &k.art);
    let old = alive::<Node3D>(model, &k.round);
    if old.is_some() && alive::<Object>(model, &k.round_art) == art {
        return true;
    }
    if !ROUND.extends(model) || ROUND.own(model) & 1 != 0 {
        return model.call(&k.ensure_round, &[]).booleanize();
    }
    let Some(art) = art else {
        return false;
    };
    let row = element(&art.get(&k.reload));
    let style = read::<StringName>(model, &k.style);
    let fallback = if style == "cylinder" {
        "grenade"
    } else {
        "rocket"
    };
    let part = row.get("round").map_or_else(
        || StringName::from(fallback),
        |v| StringName::from(&v.stringify()),
    );
    if let Some(mut old) = old {
        old.queue_free();
    }
    model.set("_round_part", &part.to_variant());
    write(model, &k.round_art, art);
    let numeric = |name: &str, default: f64| {
        row.get(name)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(default)
    };
    write(model, &k.size, numeric("prop_scale", 1.));
    let rocket = part == "rocket" || part.to_string().starts_with("res://");
    write(
        model,
        &k.long,
        if rocket {
            numeric("round_length", 0.433)
        } else {
            0.1
        },
    );
    write(model, &k.held_at, if rocket { 0.2 } else { 0.045 });
    let bores = row
        .get("bores")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    let mut mouths = PackedVector3Array::new();
    let mut points = bores.duplicate_shallow();
    if points.is_empty()
        && let Some(anchors) = row.get("anchors").map(|v| element(&v))
    {
        let key = if style == "rear_tube" {
            "rear"
        } else {
            "cylinder"
        };
        if let Some(point) = anchors.get(key) {
            points.push(&point);
        }
    }
    for point in points.iter_shared() {
        let Ok(coords) = point.try_to::<VarArray>() else {
            continue;
        };
        if coords.len() != 3 {
            continue;
        }
        let at = |n| coords.at(n).try_to_relaxed::<f64>().unwrap_or_default() as f32;
        mouths.push(Vector3::new(at(0), at(1), at(2)));
    }
    write(model, &k.mouths, mouths);
    let Some(round) = crate::gs_weapon::prop::matte_round(part) else {
        write(model, &k.round, Variant::nil());
        return false;
    };
    model.add_child(&round);
    write(model, &k.round, round);
    let mut count = bores.len().max(1) as i64;
    write(model, &k.drum, Variant::nil());
    if style != "rear_tube"
        && let Some(drum) = row.get("drum")
    {
        count = 6;
        if let Some(name) = element(&drum).get("node")
            && let Some(weapon) = alive::<Node3D>(model, &k.weapon)
            && let Some(node) = weapon
                .find_child_ex(&name.stringify())
                .owned(false)
                .done()
                .and_then(|n| n.try_cast::<Node3D>().ok())
        {
            write(model, &k.drum_rest, node.get_transform());
            write(model, &k.drum, node);
        }
    }
    write(model, &k.rounds, count);
    true
}

fn set_seated(model: &mut Gd<Node3D>, k: &RoundNames) {
    if !ROUND.extends(model) || ROUND.own(model) & 2 != 0 {
        model.call(&k.set_seated, &[true.to_variant()]);
        return;
    }
    write(model, &k.seated_in, true);
    if let Some(mut seat) = alive::<Node3D>(model, &StringName::from("_seated")) {
        seat.set_visible(true);
    }
}

fn carry(model: &mut Gd<Node3D>, now: Clock, k: &RoundNames) {
    let on = now.blend > 0.0
        && read::<Vector3>(model, &k.support_local).is_finite()
        && carries(model, k);
    if !on {
        if hide(model, k) {
            index_drum(model, 0.0, k);
        }
        return;
    }
    let made = built(model, k);
    let Some(mut gun) = Gun::of(model, k) else {
        return;
    };
    gun.blend = now.blend;
    let f = reload_at(model, now, k);
    let mut hand = gun.hand(model, f, k);
    let person = crate::aw_world_ticks::person(model);
    if let Some(mut person) = person.clone() {
        let reach = crate::aw_world_ticks::arm_reach(model, &person);
        if reach > 0.0
            && let Some(arm) = alive::<Skeleton3D>(model, &k.arm)
        {
            let bones: PackedInt32Array = read(model, &k.arm_bones);
            let shoulder = arm.get_global_transform()
                * arm.get_bone_global_pose(bones.get(0).unwrap_or(-1)).origin;
            hand = within(hand, gun.holder.origin, shoulder, reach as f32);
        }
        if read::<bool>(model, &k.person_grips)
            && read::<bool>(model, &k.two_art)
            && model.is_visible()
            && gun.weapon.is_visible()
        {
            figure_direct::grip(&mut person, hand, &k.set_support_grip);
            write(model, &k.support_sent, true);
        }
    }
    let reloading = read::<bool>(model, &k.reloading);
    if reloading && f >= ONE[1] && !read::<bool>(model, &k.seated_in) {
        set_seated(model, k);
    }
    let share = share_at(gun.rounds, f).filter(|_| reloading);
    index_drum(model, chambers(gun.rounds, share), k);
    let drawn = share.filter(|&(_, u)| made && u < IN);
    let (Some((_, u)), Some(mut round)) = (drawn, alive::<Node3D>(model, &k.round)) else {
        hide(model, k);
        return;
    };
    // Tip toward the muzzle, held by its middle (the part stands along +Y with its base at the origin).
    let forward = gun.forward(model, k);
    let turn = Basis::from_quaternion(Quaternion::from_rotation_arc(Vector3::UP, forward))
        .scaled(Vector3::ONE * gun.scale(model, k) as f32);
    let held = held_up(gun.style, read(model, &k.held_at), u) as f32;
    if person.is_some()
        && let Some(palm) = drawn_palm(model, k)
    {
        hand = palm;
    }
    round.set_global_transform(Transform3D::new(
        turn,
        hand - turn * Vector3::new(0.0, held, 0.0),
    ));
    round.set_visible(true);
}

/// The round a watcher sees a launcher reloaded with.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWorldRound {}

#[godot_api]
impl GSSimWorldRound {
    /// Puts the support hand on its rounds' path and each round in it, from the belt until it is in the gun. Runs after the
    /// frame's pose, so it replaces the hand point the magazine reload's path gave.
    #[func]
    fn carry(mut model: Gd<Node3D>) {
        crate::calls::hit("GSSimWorldRound.carry");
        let now = KEYS.with(|k| Clock {
            blend: read(&model, &k.blend),
            time: read(&model, &k.time),
        });
        carry_at(&mut model, now);
    }

    /// Where the hand is asked to be `f` of the way through the reload.
    #[func]
    fn hand(mut model: Gd<Node3D>, f: f64) -> Vector3 {
        crate::calls::hit("GSSimWorldRound.hand");
        KEYS.with(|k| Gun::of(&model, k).map_or(Vector3::ZERO, |gun| gun.hand(&mut model, f, k)))
    }

    /// Which round is in hand at `f` (x, -1 before the first) and how far through its own share it is (y).
    #[func]
    fn share(rounds: i64, f: f64) -> Vector2 {
        crate::calls::hit("GSSimWorldRound.share");
        share_at(rounds.max(1), f).map_or(Vector2::new(-1.0, 0.0), |(i, u)| {
            Vector2::new(i as f32, u as f32)
        })
    }

    /// Where round `i` goes into the gun, in the world.
    #[func]
    fn mouth(mut model: Gd<Node3D>, i: i64) -> Vector3 {
        crate::calls::hit("GSSimWorldRound.mouth");
        KEYS.with(|k| Gun::of(&model, k).map_or(Vector3::ZERO, |gun| gun.mouth(&mut model, i, k)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_round_leaves_the_belt_at_a_quarter() {
        assert!(share_at(1, 0.24).is_none());
        assert_eq!(share_at(1, 0.25), Some((0, 0.0)));
        let (i, u) = share_at(1, ONE[1]).unwrap();
        assert_eq!(i, 0);
        assert!((u - IN).abs() < 1e-9);
    }

    #[test]
    fn the_last_of_several_is_in_at_the_end() {
        let (i, u) = share_at(6, SEVERAL[1] - 1e-9).unwrap();
        assert_eq!(i, 5);
        assert!((u - IN).abs() < 1e-6);
    }

    #[test]
    fn a_tube_lets_the_hand_slide_to_the_tail() {
        assert_eq!(held_up(Some(Style::Muzzle), 0.2, 1.0), 0.2);
        assert_eq!(held_up(Some(Style::Rear), 0.2, LINED), 0.2);
        assert_eq!(held_up(Some(Style::Cylinder), 0.045, IN), 0.0);
    }

    #[test]
    fn the_drum_rests_with_no_round_in_hand() {
        assert_eq!(chambers(6, None), 0.0);
        assert_eq!(chambers(6, Some((0, 0.0))), 6.0);
        assert_eq!(chambers(6, Some((5, UP))), 0.0);
    }
}
