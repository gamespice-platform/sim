//! `GSPropBody`: what a use, a shot, a throw, a ride or a replicated state does to one toy.
//!
//! Every `stock_*` is the stock script's own rule and asks a script only for a hook a class overrides; the function
//! without the prefix first asks the toy whether it overrides the rule itself.

use std::f32::consts::{PI, TAU};

use godot::classes::base_material_3d::Feature;
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{Node3D, PhysicsServer3D, RigidBody3D, Script, StandardMaterial3D, Time};
use godot::prelude::*;

use crate::game_frame::{float, obj};
use crate::stock::Stock;

pub(super) type Obj = Gd<Object>;

const USE: u32 = 1;
const HIT: u32 = 1 << 1;
const LAUNCH: u32 = 1 << 2;
const CARRY: u32 = 1 << 3;
const FLIP: u32 = 1 << 4;
const RESET: u32 = 1 << 5;
const USABLE: u32 = 1 << 6;
const WAKE: u32 = 1 << 7;
const NUDGE: u32 = 1 << 8;
const AXES: u32 = 1 << 9;
const PIVOT: u32 = 1 << 10;
const BUMP: u32 = 1 << 11;
const SET_ON: u32 = 1 << 12;
const LINKS: u32 = 1 << 13;
const SPIN_BY: u32 = 1 << 14;
const SHOW_ON: u32 = 1 << 15;
const WORLD_SPIN: u32 = 1 << 16;
const POSE: u32 = 1 << 17;
const MEASURE: u32 = 1 << 18;
const LOOKS: u32 = 1 << 19 | 1 << 20;

/// What a class of `GSPropBody` may override, in the order of the bits above. A hook the stock script no longer
/// declares still counts when a class declares it.
static TOY: Stock = Stock::new(
    "gs_prop_toy.gd",
    &[
        "use",
        "hit",
        "launch_for",
        "carry",
        "flip",
        "reset",
        "usable",
        "_wake",
        "_nudge",
        "_axes",
        "_pivot_global",
        "_bump_count",
        "_set_on",
        "_flip_links",
        "_spin_by",
        "_show_on",
        "_world_spin",
        "_pose",
        "_measure_spin",
        "_mat",
        "_colour",
    ],
);

thread_local! {
    static LOOK: Option<Gd<Script>> = try_load("res://addons/gs_props/toys/gs_prop_toy_look.gd").ok();
}

/// Whether `toy` answers hook `bit` with a script of its own (or is no `GSPropBody` at all).
fn own(toy: &Obj, bit: u32) -> bool {
    !TOY.extends(toy) || TOY.own(toy) & bit != 0
}

pub(super) fn is_toy(of: &Obj) -> bool {
    TOY.extends(of)
}

pub(super) fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

fn vector(of: &Obj, name: &str) -> Vector3 {
    of.get(name).try_to().unwrap_or(Vector3::ZERO)
}

pub(super) fn kind(toy: &Obj) -> String {
    toy.get("kind").stringify().to_string()
}

pub(super) fn def(toy: &Obj) -> VarDictionary {
    toy.get("def").try_to().unwrap_or_default()
}

/// A number of the definition, or `or` when it has none.
pub(super) fn number(def: &VarDictionary, key: &str, or: f64) -> f64 {
    def.get(key).map_or(or, |v| float(&v))
}

pub(super) fn body(toy: &Obj) -> Option<Gd<RigidBody3D>> {
    obj(toy, "body")?.try_cast().ok()
}

fn node(toy: &Obj) -> Option<Gd<Node3D>> {
    toy.clone().try_cast().ok()
}

fn wide(v: Vector3) -> f32 {
    Vector2::new(v.x, v.z).length()
}

pub(super) fn bump(toy: &mut Obj) {
    if own(toy, BUMP) {
        toy.call("_bump_count", &[]);
        return;
    }
    let count = (toy.get("count").try_to_relaxed::<i64>().unwrap_or_default() + 1) % 256;
    toy.set("count", &count.to_variant());
}

fn wake(toy: &mut Obj, body: &mut Gd<RigidBody3D>) {
    if own(toy, WAKE) {
        toy.call("_wake", &[]);
    } else if body.is_sleeping() {
        body.set_sleeping(false);
    }
}

/// `GSPropBodyLook.material` of the toy's colour `index` at roughness 0.3, out of the look's own cache.
fn paint(toy: &Obj, part: &str, index: usize, emit: f32) {
    let Some(mut mesh) = obj(toy, part) else {
        return;
    };
    let colours = def(toy)
        .get("colours")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    let colour = if TOY.own(toy) & LOOKS != 0 {
        // A script with its own `_colour` still picks the bulb's.
        toy.clone()
            .call("_colour", vslice![index as i64])
            .try_to()
            .unwrap_or(Color::WHITE)
    } else if colours.is_empty() {
        Color::WHITE
    } else {
        colours
            .at(index % colours.len())
            .try_to()
            .unwrap_or(Color::WHITE)
    };
    let key = GString::from(&format!("{}|0.30|{emit:.2}", colour.to_html()));
    let mut cache = LOOK
        .with(|look| {
            look.as_ref()
                .and_then(|s| s.get("_materials").try_to::<VarDictionary>().ok())
        })
        .unwrap_or_default();
    let known = cache
        .get(&key)
        .and_then(|m| m.try_to::<Gd<StandardMaterial3D>>().ok());
    let material = known.unwrap_or_else(|| {
        let mut made = StandardMaterial3D::new_gd();
        made.set_albedo(colour);
        made.set_roughness(0.3);
        if emit > 0.0 {
            made.set_feature(Feature::EMISSION, true);
            made.set_emission(colour);
            made.set_emission_energy_multiplier(emit);
        }
        cache.set(&key, &made);
        made
    });
    mesh.set("material_override", &material.to_variant());
}

/// `_show_on`: the cap, the bulb, the light and the jets of a toy that is on or off.
fn stock_show_on(toy: &mut Obj) {
    let on = flag(toy, "on");
    if TOY.own(toy) & LOOKS != 0 {
        if let Some(mut cap) = obj(toy, "_cap") {
            let paint = toy.call("_mat", vslice![if on { 2 } else { 1 }, 0.3]);
            cap.set("material_override", &paint);
        }
    } else {
        paint(toy, "_cap", if on { 2 } else { 1 }, 0.0);
    }
    paint(toy, "_bulb", 1, if on { 2.5 } else { 0.0 });
    for (part, field, value) in [
        ("_light", "visible", on),
        ("_jets", "emitting", on),
        ("_water", "visible", true),
    ] {
        if let Some(mut part) = obj(toy, part) {
            part.set(field, &value.to_variant());
        }
    }
}

fn show_on(toy: &mut Obj) {
    if own(toy, SHOW_ON) {
        toy.call("_show_on", &[]);
    } else {
        stock_show_on(toy);
    }
}

fn set_on(toy: &mut Obj, on: bool) {
    if own(toy, SET_ON) {
        toy.call("_set_on", vslice![on]);
        return;
    }
    toy.set("on", &on.to_variant());
    show_on(toy);
}

fn stock_flip(toy: &mut Obj) -> bool {
    let on = !flag(toy, "on");
    toy.set("on", &on.to_variant());
    bump(toy);
    show_on(toy);
    on
}

/// A switch flips every toy it is linked to and shows the first one's state itself; unlinked, it just flips.
fn flip_links(toy: &mut Obj) {
    if own(toy, LINKS) {
        toy.call("_flip_links", &[]);
        return;
    }
    let mut now = !flag(toy, "on");
    let link = toy.get("link_fn").try_to::<Callable>().ok();
    if let Some(link) = link.filter(Callable::is_valid) {
        let links = toy
            .get("links")
            .try_to::<PackedInt32Array>()
            .unwrap_or_default();
        for (i, id) in links.as_slice().iter().enumerate() {
            let lit = link.call(vslice![i64::from(*id)]);
            if i == 0
                && let Ok(lit) = lit.try_to::<bool>()
            {
                now = lit;
            }
        }
    }
    set_on(toy, now);
}

fn axes(toy: &mut Obj, kind: &str) -> Vector3 {
    if own(toy, AXES) {
        return toy.call("_axes", &[]).try_to().unwrap_or(Vector3::ZERO);
    }
    match kind {
        "swing" => Vector3::new(1.0, 0.0, 0.0),
        "seesaw" => Vector3::new(0.0, 0.0, 1.0),
        "spinner" => Vector3::new(0.0, 1.0, 0.0),
        "bag" | "wobble" => Vector3::new(1.0, 0.0, 1.0),
        _ => Vector3::ZERO,
    }
}

fn pivot(toy: &mut Obj, node: &Gd<Node3D>) -> Vector3 {
    if own(toy, PIVOT) {
        return toy
            .call("_pivot_global", &[])
            .try_to()
            .unwrap_or(Vector3::ZERO);
    }
    node.get_global_transform() * vector(toy, "_pivot")
}

/// A change of velocity at `point`, turned into the spins this kind allows, as a point mass there would take it.
fn nudge(toy: &mut Obj, point: Vector3, velocity: Vector3, kind: &str) {
    if own(toy, NUDGE) {
        toy.call("_nudge", vslice![point, velocity]);
        return;
    }
    let Some(node) = node(toy) else {
        return;
    };
    let arm = point - pivot(toy, &node);
    let spin = arm.cross(velocity) / arm.length_squared().max(0.04);
    let turned = (node.get_global_basis().inverse() * spin) * axes(toy, kind);
    let next = vector(toy, "_spin") + turned;
    toy.set("_spin", &next.to_variant());
}

fn spin_by(toy: &mut Obj, rim: f32, width: f32) {
    if own(toy, SPIN_BY) {
        toy.call("_spin_by", vslice![rim]);
        return;
    }
    let mut spin = vector(toy, "_spin");
    spin.y = (spin.y + rim / (width * 0.5).max(0.1)).clamp(-4.0, 4.0);
    toy.set("_spin", &spin.to_variant());
}

pub(super) fn usable(toy: &mut Obj) -> bool {
    if own(toy, USABLE) {
        return toy.call("usable", &[]).booleanize();
    }
    def(toy)
        .get("use")
        .is_some_and(|verb| !verb.stringify().is_empty())
}

#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn stock_use(toy: &mut Obj, origin: Vector3, direction: Vector3) -> bool {
    if !flag(toy, "authoritative") || !usable(toy) {
        return false;
    }
    let Some(here) = node(toy) else {
        return false;
    };
    let flat = Vector3::new(direction.x, 0.0, direction.z);
    let flat = if flat.length_squared() > 0.0001 {
        flat.normalized()
    } else {
        -here.get_global_basis().col_c()
    };
    let def = def(toy);
    let speed = number(&def, "kick", 0.0) as f32;
    let size = vector(toy, "_size");
    let kind = kind(toy);
    match kind.as_str() {
        "ball" | "pin" | "barrel" | "tyre" => {
            let Some(mut body) = body(toy) else {
                return false;
            };
            let light = kind == "ball" && number(&def, "mass", 1.0) < 3.0;
            let lift = if light { speed * 0.35 } else { 0.0 };
            let at = if kind == "pin" {
                Vector3::new(0.0, size.y * 0.3, 0.0)
            } else {
                Vector3::ZERO
            };
            wake(toy, &mut body);
            let push = (flat * speed + Vector3::new(0.0, lift, 0.0)) * body.get_mass();
            body.apply_impulse_ex(push).position(at).done();
        }
        "swing" | "bag" => {
            let Some(body) = body(toy) else {
                return false;
            };
            nudge(toy, body.get_global_position(), flat * speed, &kind);
        }
        "seesaw" => {
            // Down at the end nearer the person, as a hand on it would.
            let Some(body) = body(toy) else {
                return false;
            };
            let frame = body.get_global_transform();
            let near = (frame.affine_inverse() * origin).x;
            let side = if near < 0.0 { -1.0 } else { 1.0 };
            let end = frame * Vector3::new(side * size.x * 0.45, 0.0, 0.0);
            nudge(toy, end, Vector3::new(0.0, -speed, 0.0), &kind);
        }
        "spinner" => {
            let Some(body) = body(toy) else {
                return false;
            };
            let mut arm = origin - body.get_global_position();
            arm.y = 0.0;
            let tangent = if arm.length() > 0.01 {
                Vector3::UP.cross(arm.normalized())
            } else {
                flat
            };
            let rim = if tangent.dot(flat) < 0.0 {
                -speed
            } else {
                speed
            };
            spin_by(toy, rim, size.x);
        }
        "switch" => flip_links(toy),
        "lamp" | "fountain" => {
            let on = !flag(toy, "on");
            set_on(toy, on);
        }
        "horn" | "bell" => {}
        _ => return false,
    }
    bump(toy);
    true
}

pub(super) fn used(toy: &mut Obj, origin: Vector3, direction: Vector3) -> bool {
    if own(toy, USE) {
        return toy.call("use", vslice![origin, direction]).booleanize();
    }
    stock_use(toy, origin, direction)
}

#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn stock_hit(toy: &mut Obj, point: Vector3, direction: Vector3, impulse: f64) -> bool {
    if !flag(toy, "authoritative") || impulse <= 0.0 {
        return false;
    }
    let kind = kind(toy);
    // A bell is rung by a shot as by a hand: its count moves, which every client hears.
    if kind == "bell" {
        bump(toy);
        return true;
    }
    let Some(mut body) = body(toy) else {
        return false;
    };
    let push = direction.normalized_or_zero() * impulse as f32;
    if flag(toy, "_driven") {
        let mass = number(&def(toy), "mass", 1.0).max(0.1);
        nudge(toy, point, push / mass as f32, &kind);
        return true;
    }
    wake(toy, &mut body);
    let lever = point - body.get_global_position();
    body.apply_impulse_ex(push).position(lever).done();
    true
}

pub(super) fn struck(toy: &mut Obj, point: Vector3, direction: Vector3, impulse: f64) -> bool {
    if own(toy, HIT) {
        return toy
            .call("hit", vslice![point, direction, impulse])
            .booleanize();
    }
    stock_hit(toy, point, direction, impulse)
}

fn stock_launch(toy: &Obj, feet: Vector3, velocity: Vector3) -> Option<Vector3> {
    let kind = kind(toy);
    if (kind != "bouncer" && kind != "pad") || velocity.y > 0.5 {
        return None;
    }
    let frame = node(toy)?.get_global_transform();
    let local = frame.affine_inverse() * feet;
    let size = vector(toy, "_size");
    if (local.y - size.y).abs() > 0.15 {
        return None;
    }
    let launch = def(toy)
        .get("launch")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(Vector3::ZERO);
    if kind == "bouncer" {
        let up = launch.y.max(-velocity.y * 0.5);
        return (wide(local) <= size.x * 0.5 * 0.85)
            .then(|| Vector3::new(velocity.x, up, velocity.z));
    }
    if local.x.abs() > size.x * 0.5 || local.z.abs() > size.z * 0.5 {
        return None;
    }
    Some(frame.basis * launch + Vector3::new(velocity.x, 0.0, velocity.z) * 0.25)
}

pub(super) fn launch(toy: &mut Obj, feet: Vector3, velocity: Vector3) -> Option<Vector3> {
    if own(toy, LAUNCH) {
        let out = toy.call("launch_for", vslice![feet, velocity]);
        return out.try_to::<Vector3>().ok().filter(|v| v.is_finite());
    }
    stock_launch(toy, feet, velocity)
}

fn world_spin(toy: &mut Obj) -> Vector3 {
    if own(toy, WORLD_SPIN) {
        return toy
            .call("_world_spin", &[])
            .try_to()
            .unwrap_or(Vector3::ZERO);
    }
    if !flag(toy, "authoritative") {
        return vector(toy, "_shown_spin");
    }
    node(toy).map_or(Vector3::ZERO, |n| {
        n.get_global_basis() * vector(toy, "_spin")
    })
}

/// How far a turning roundabout moves somebody standing on it, and how far round: about the hub, not along a tangent,
/// which would walk a rider outwards until they fell off.
#[allow(clippy::cast_possible_truncation)] // a Basis' width
fn stock_carry(toy: &mut Obj, feet: Vector3, delta: f64) -> Option<(Vector3, f64)> {
    if delta <= 0.0 || kind(toy) != "spinner" {
        return None;
    }
    let hub = body(toy)?.get_global_position();
    let spin = f64::from(world_spin(toy).y);
    let local = feet - hub;
    if spin.abs() < 0.01
        || wide(local) > vector(toy, "_size").x * 0.5 + 0.1
        || local.y.abs() > 0.3
    {
        return None;
    }
    let turn = spin * delta;
    let moved = local.rotated(Vector3::UP, turn as f32);
    let offset = Vector3::new(moved.x - local.x, 0.0, moved.z - local.z);
    Some((offset, turn))
}

fn carried(ride: Option<(Vector3, f64)>) -> VarDictionary {
    ride.map_or_else(
        VarDictionary::new,
        |(offset, yaw)| vdict! { "offset": offset, "yaw": yaw },
    )
}

/// `carry`: `{offset, yaw}`, or empty.
pub(super) fn carry(toy: &mut Obj, feet: Vector3, delta: f64) -> VarDictionary {
    if own(toy, CARRY) {
        return toy
            .call("carry", vslice![feet, delta])
            .try_to()
            .unwrap_or_default();
    }
    carried(stock_carry(toy, feet, delta))
}

fn stock_reset(toy: &mut Obj) {
    let on = toy
        .get("placement")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|p| p.get("on"))
        .or_else(|| def(toy).get("on"))
        .is_some_and(|v| v.booleanize());
    toy.set("on", &on.to_variant());
    show_on(toy);
    let Some(mut body) = body(toy) else {
        return;
    };
    if !flag(toy, "authoritative") {
        return;
    }
    if flag(toy, "_driven") {
        for part in ["_angle", "_spin", "_torque"] {
            toy.set(part, &Vector3::ZERO.to_variant());
        }
        if own(toy, POSE) {
            toy.call("_pose", &[]);
        } else {
            let at = vector(toy, "_pivot") + vector(toy, "_hang");
            body.set_transform(Transform3D::new(Basis::IDENTITY, at));
        }
        return;
    }
    let rest = toy
        .get("rest")
        .try_to::<Transform3D>()
        .unwrap_or(Transform3D::IDENTITY);
    body.set_linear_velocity(Vector3::ZERO);
    body.set_angular_velocity(Vector3::ZERO);
    PhysicsServer3D::singleton().body_set_state(
        body.get_rid(),
        BodyState::TRANSFORM,
        &rest.to_variant(),
    );
    body.set_global_transform(rest);
    body.set_sleeping(true);
}

pub(super) fn reset(toy: &mut Obj) {
    if own(toy, RESET) {
        toy.call("reset", &[]);
    } else {
        stock_reset(toy);
    }
}

/// A client's own reading of how fast a driven part turns, from the poses it is shown. `delta` below 0 is the clock's.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn measure(toy: &mut Obj, turned: Basis, delta: f64) {
    if own(toy, MEASURE) {
        toy.call("_measure_spin", vslice![turned, delta]);
        return;
    }
    let now = i64::try_from(Time::singleton().get_ticks_usec()).unwrap_or(i64::MAX);
    let last = toy.get("_shown_usec").try_to_relaxed::<i64>().unwrap_or(-1);
    if last < 0 {
        toy.set("_shown_usec", &now.to_variant());
        toy.set("_shown_basis", &turned.to_variant());
        return;
    }
    let dt = if delta >= 0.0 {
        delta
    } else {
        (now - last) as f64 / 1_000_000.0
    };
    // The same pose twice in one frame (a state, then its interpolation) measures nothing.
    if dt < 0.0005 {
        return;
    }
    let before = toy
        .get("_shown_basis")
        .try_to::<Basis>()
        .unwrap_or(Basis::IDENTITY);
    toy.set("_shown_usec", &now.to_variant());
    toy.set("_shown_basis", &turned.to_variant());
    if dt > 0.5 {
        toy.set("_shown_spin", &Vector3::ZERO.to_variant());
        return;
    }
    let change = (turned * before.transposed())
        .orthonormalized()
        .get_quaternion();
    let mut angle = change.get_angle();
    let mut spin = Vector3::ZERO;
    if angle > 0.000_01 {
        if angle > PI {
            angle -= TAU;
        }
        if let Some(axis) = change.get_axis().try_normalized() {
            spin = axis * (angle / dt as f32);
        }
    }
    // Halfway to each new reading: a frame's jitter in the interpolation is not a lurch.
    let shown = vector(toy, "_shown_spin").lerp(spin, 0.5);
    toy.set("_shown_spin", &shown.to_variant());
}

/// `GSSimPropToy`: the rules of one `GSPropBody`. The script's methods of the same names are one call here each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropToy {}

#[godot_api]
impl GSSimPropToy {
    #[func]
    fn use_toy(&self, mut toy: Obj, origin: Vector3, direction: Vector3) -> bool {
        crate::calls::hit("GSSimPropToy.use_toy");
        stock_use(&mut toy, origin, direction)
    }

    #[func]
    fn hit(&self, mut toy: Obj, point: Vector3, direction: Vector3, impulse: f64) -> bool {
        crate::calls::hit("GSSimPropToy.hit");
        stock_hit(&mut toy, point, direction, impulse)
    }

    /// `Vector3.INF` when it throws nobody.
    #[func]
    fn launch_for(&self, toy: Obj, feet: Vector3, velocity: Vector3) -> Vector3 {
        crate::calls::hit("GSSimPropToy.launch_for");
        stock_launch(&toy, feet, velocity).unwrap_or(Vector3::INF)
    }

    #[func]
    fn carry(&self, mut toy: Obj, feet: Vector3, delta: f64) -> VarDictionary {
        crate::calls::hit("GSSimPropToy.carry");
        carried(stock_carry(&mut toy, feet, delta))
    }

    #[func]
    fn surface_velocity(&self, mut toy: Obj, point: Vector3) -> Vector3 {
        crate::calls::hit("GSSimPropToy.surface_velocity");
        if !flag(&toy, "_driven") || body(&toy).is_none() {
            return Vector3::ZERO;
        }
        let Some(node) = node(&toy) else {
            return Vector3::ZERO;
        };
        let arm = point - pivot(&mut toy, &node);
        world_spin(&mut toy).cross(arm)
    }

    #[func]
    fn flip(&self, mut toy: Obj) -> bool {
        crate::calls::hit("GSSimPropToy.flip");
        stock_flip(&mut toy)
    }

    #[func]
    fn show_on(&self, mut toy: Obj) {
        crate::calls::hit("GSSimPropToy.show_on");
        stock_show_on(&mut toy);
    }

    #[func]
    fn reset(&self, mut toy: Obj) {
        crate::calls::hit("GSSimPropToy.reset");
        stock_reset(&mut toy);
    }

    #[func]
    fn show_state(
        &self,
        mut toy: Obj,
        at: Vector3,
        rotation: Quaternion,
        on: bool,
        count: i64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimPropToy.show_state");
        if !flag(&toy, "authoritative")
            && let Some(mut body) = body(&toy)
        {
            let turned = if rotation.length_squared() > 0.0 {
                Basis::from_quaternion(rotation.normalized())
            } else {
                Basis::IDENTITY
            };
            if flag(&toy, "_driven") {
                measure(&mut toy, turned, delta);
            }
            body.set_global_transform(Transform3D::new(turned, at));
        }
        if on != flag(&toy, "on") {
            toy.set("on", &on.to_variant());
            show_on(&mut toy);
        }
        toy.set("count", &count.to_variant());
    }
}

/// The box's flip of one linked toy.
pub(super) fn flipped(toy: &mut Obj) -> bool {
    if own(toy, FLIP) {
        return toy.call("flip", &[]).booleanize();
    }
    stock_flip(toy)
}
