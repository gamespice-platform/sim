//! What a first-person weapon model does and says for one shot: its kick, belt and bolt, and where the flash and the
//! spent case leave it. A view model that replaces one of these answers for itself.

use super::rig_hooks::GSSimRigHooks;
use crate::names::{alive, held, names, read, write};
use crate::stock::Stock;
use godot::classes::{Geometry3D, MeshInstance3D, RandomNumberGenerator};
use godot::global::is_zero_approx;
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(feature = "world_hold")]
static CHARGE: Stock = Stock::new("aw_charge_fx.gd", &["note_fired"]);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["muzzle_transform"]);
static WORLD: Stock = Stock::new("aw_world_model.gd", &["muzzle_transform", "_eject_port_of"]);
static PORT_HOOK: Stock = Stock::new("aw_view_model.gd", &["_eject_port_of"]);

const HOOKS: &[&str] = &[
    "on_used",
    "note_fired",
    "flash_scale",
    "muzzle_transform",
    "eject_transform",
    "ejects",
    "eject_speed",
    "eject_scale",
    "eject_follow",
    "barrel_node",
    "is_scoped",
];
const ON_USED: u32 = 1;
const NOTE_FIRED: u32 = 2;
const FLASH_SCALE: u32 = 4;
const MUZZLE: u32 = 8;
const EJECT_TRANSFORM: u32 = 16;
const EJECTS: u32 = 32;
const EJECT_SPEED: u32 = 64;
const EJECT_SCALE: u32 = 128;
const EJECT_FOLLOW: u32 = 256;
const BARREL: u32 = 512;
const IS_SCOPED: u32 = 1024;
static VIEW: Stock = Stock::new("aw_view_model.gd", HOOKS);

/// `AwViewModel.AIMED_FLASH`, `CYCLE_WAIT` and `HandReach.eject_local`'s own port.
const AIMED_FLASH: f64 = 0.3;
const CYCLE_WAIT: f64 = 0.12;
const PORT: Vector3 = Vector3::new(0.9, 0.72, 0.55);

names!(Keys {
    on_used,
    note_fired,
    flash_scale,
    muzzle_transform,
    eject_transform,
    ejects,
    eject_speed,
    eject_scale,
    eject_follow,
    barrel_node,
    is_scoped,
    aim_fov_scale,
    used,
    kind,
    recoil,
    recoil_signed,
    fire_interval,
    swing,
    throw,
    rounds,
    _pose,
    _belt,
    _target,
    _still,
    visible,
    _weapon,
    _art,
    _seq,
    _frame,
    _muzzle,
    _aim_fraction,
    _loaded_round,
    _rounds_in,
    _reload_step,
    _charge_fx,
    _eject_port_of,
    cycle_style,
    cycle_time,
    bolt_node,
    _cycle_t,
    _cycle_wait,
    _cycle_len,
    _cycle_heard,
    eject_port,
    model_path,
    tunables,
    feel,
    weight,
    _rng,
    _inspect,
    _inspect_weight,
    _kick_rotation_velocity,
    _kick_velocity,
    _extra_pitch_velocity,
    _extra_back_velocity,
    kick_pitch,
    kick_knee,
    kick_yaw,
    kick_roll,
    kick_back,
    kick_back_max,
    kick_min,
    kick_min_back,
    kick_response,
    kick_rate_ref,
    kick_rate_max,
    stream_kick,
    stream_back,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    /// A model's path and port fractions to the port in the model's own space.
    static PORTS: RefCell<HashMap<(String, [u32; 3]), Vector3>> = RefCell::default();
}

/// Where a shot is drawn from: ahead of the eye through a scope, else the gun's own muzzle.
pub(super) enum Seat {
    Eye(Transform3D),
    Gun(Transform3D),
}

/// A spent case as it leaves the gun.
pub(super) struct Case {
    pub(super) port: Transform3D,
    pub(super) speed: f64,
    pub(super) scale: f64,
    pub(super) follow: Callable,
}

/// The answer of a view that replaces [param hook]; none for the stock one.
fn own(view: &Gd<Node3D>, hook: u32, name: &StringName, args: &[Variant]) -> Option<Variant> {
    if VIEW.extends(view) {
        if VIEW.own(view) & hook == 0 {
            return None;
        }
    } else if !view.has_method(name) {
        return Some(Variant::nil());
    }
    Some(view.clone().call(name, args))
}

fn number(of: &Gd<impl Inherits<Object>>, name: &StringName) -> f64 {
    crate::game_frame::float(&of.upcast_ref().get(name))
}

/// `AwViewModel.on_used`.
pub(crate) fn on_used(view: &mut Gd<Node3D>, outcome: &Gd<Object>) {
    KEYS.with(|k| {
        if own(view, ON_USED, &k.on_used, &[outcome.to_variant()]).is_none() {
            stock_used(view, outcome, k);
        }
    });
}

/// The stock `on_used`, for the view's own method.
pub(super) fn used(view: &mut Gd<Node3D>, outcome: &Gd<Object>) {
    KEYS.with(|k| stock_used(view, outcome, k));
}

fn stock_used(view: &mut Gd<Node3D>, outcome: &Gd<Object>, k: &Keys) {
    if !read::<bool>(outcome, &k.used) {
        return;
    }
    let Some(mut pose) = held::<Object>(view, &k._pose) else {
        return;
    };
    let gap = number(view, &k.fire_interval);
    write(&mut pose, &k.fire_interval, gap);
    punch(
        &mut pose,
        read(outcome, &k.recoil),
        read(outcome, &k.recoil_signed),
        k,
    );
    let kind = read::<StringName>(outcome, &k.kind);
    if kind == "shot" || kind == "spawn" {
        if let Some(mut belt) = alive::<Object>(view, &k._belt) {
            let target = number(&belt, &k._target) + 1.0;
            write(&mut belt, &k._target, target);
            write(&mut belt, &k._still, 0.0);
            write(&mut belt, &k.visible, true);
        }
        if loaded_round(view, k).is_some() {
            // The round left: hidden before the rig's next count says so.
            write(view, &k._rounds_in, 0_i64);
            #[cfg(feature = "world_hold")]
            crate::weapon_fx::reload_step::GSSimViewReloadStep::rounds(view.clone());
            #[cfg(not(feature = "world_hold"))]
            if let Some(mut step) = held::<Object>(view, &k._reload_step) {
                step.call(&k.rounds, &[view.to_variant()]);
            }
        }
        start_cycle(view, gap, k);
    } else if kind == "swing" {
        super::action::swing(&mut pose);
    } else if kind == "throw" {
        super::action::throw(&mut pose);
    }
}

fn loaded_round(view: &mut Gd<Node3D>, k: &Keys) -> Option<Gd<Node3D>> {
    let weapon = alive::<Node3D>(view, &k._weapon);
    let kept = alive::<Node3D>(view, &k._loaded_round);
    if let (Some(kept), Some(weapon)) = (&kept, &weapon) {
        if kept.get_parent().map(|p| p.instance_id()) == Some(weapon.instance_id()) {
            return Some(kept.clone());
        }
    }
    let node = weapon.and_then(|w| w.get_node_or_null("LoadedRound"));
    let found = node.and_then(|n| n.try_cast::<Node3D>().ok());
    if found.is_some() || kept.is_some() {
        view.set(&k._loaded_round, &found.to_variant());
    }
    found
}

/// `AwViewModel._start_cycle`: the bolt or slide sets off for a shot [param interval] seconds before the next.
fn start_cycle(view: &mut Gd<Node3D>, interval: f64, k: &Keys) {
    let Some(art) = held::<Object>(view, &k._art) else {
        return;
    };
    let style = read::<StringName>(&art, &k.cycle_style);
    let time = number(&art, &k.cycle_time);
    if style.is_empty()
        || time <= 0.0
        || read::<StringName>(&art, &k.bolt_node).is_empty()
        || held::<Object>(view, &k._seq).is_some()
    {
        return;
    }
    let (wait, len) = cycle(style == "slide", time, interval);
    write(view, &k._cycle_wait, wait);
    write(view, &k._cycle_len, len);
    write(view, &k._cycle_t, 0.0);
    write(view, &k._cycle_heard, 0_i64);
}

/// The beat before the action moves and how long it takes, in seconds.
fn cycle(slide: bool, time: f64, interval: f64) -> (f64, f64) {
    let gap = if interval > 0.0 {
        interval
    } else {
        time + CYCLE_WAIT
    };
    if slide {
        // A slide is blown back by the shot itself: no beat for the recoil, home before the next round.
        return (0.0, time.min(gap * 0.8).max(0.03));
    }
    let wait = CYCLE_WAIT.min(gap * 0.25);
    (wait, time.min(gap - wait - 0.02).max(0.05))
}

/// [`punch`] for a pose outside a view.
pub(crate) fn punch_pose(pose: &mut Gd<Object>, recoil: Vector2, signed: bool) {
    KEYS.with(|k| punch(pose, recoil, signed, k));
}

/// `AwWeaponPose.punch`: a recoil of pitch and yaw goes into the pose's springs.
fn punch(pose: &mut Gd<Object>, recoil: Vector2, signed: bool, k: &Keys) {
    if !recoil.is_finite() {
        return;
    }
    let inspect = number(pose, &k._inspect);
    if inspect < 1.0 {
        let weight = number(pose, &k._inspect_weight).min(0.999);
        write(pose, &k._inspect, inspect.max(0.0));
        write(pose, &k._inspect_weight, weight);
    }
    let (Some(t), Some(mut rng)) = (
        held::<Object>(pose, &k.tunables),
        held::<RandomNumberGenerator>(pose, &k._rng),
    ) else {
        return;
    };
    let of = |name: &StringName| number(&t, name);
    let (x, y) = (f64::from(recoil.x), f64::from(recoil.y));
    let scale = number(pose, &k.feel).max(0.0);
    let bend = |r: f64| r / (1.0 + r * of(&k.kick_knee).max(0.0));
    let climb = bend(x.max(0.0)) * of(&k.kick_pitch) * scale;
    let left = if signed { y < 0.0 } else { rng.randf() < 0.5 };
    let side = bend(y.abs()) * of(&k.kick_yaw) * scale * if left { -1.0 } else { 1.0 };
    let gap = number(pose, &k.fire_interval);
    let rate = if gap > 0.0 {
        (of(&k.kick_rate_ref) / gap).clamp(1.0, of(&k.kick_rate_max).max(1.0))
    } else {
        1.0
    };
    let weight = number(pose, &k.weight).clamp(0.5, 4.0);
    let omega = of(&k.kick_response).max(1.0) * rate / weight.sqrt();
    let turn = omega * std::f64::consts::E;
    let push = omega * 1.3 * std::f64::consts::E;

    let roll = side * of(&k.kick_roll);
    let kick = Vector3::new(climb as f32, side as f32, roll as f32);
    let spin = read::<Vector3>(pose, &k._kick_rotation_velocity) + kick * turn as f32;
    write(pose, &k._kick_rotation_velocity, spin);
    let back = number(pose, &k._kick_velocity)
        + (climb * of(&k.kick_back)).min(of(&k.kick_back_max)) * push;
    write(pose, &k._kick_velocity, back);

    let (pitch, extra) = if x > 0.0 && of(&k.kick_min) > 0.0 {
        let lacking = (of(&k.kick_min) * scale - climb).max(0.0);
        (lacking * turn, lacking * of(&k.kick_min_back) * push)
    } else if is_zero_approx(x) && of(&k.stream_kick) > 0.0 {
        let shake = f64::from(rng.randf_range(-1.0, 1.0));
        (
            shake * of(&k.stream_kick) * scale * turn,
            of(&k.stream_back) * scale * turn,
        )
    } else {
        return;
    };
    let pitch = number(pose, &k._extra_pitch_velocity) + pitch;
    let extra = number(pose, &k._extra_back_velocity) + extra;
    write(pose, &k._extra_pitch_velocity, pitch);
    write(pose, &k._extra_back_velocity, extra);
}

/// `AwWeaponRig.draws_shots` for a rig with effects: the view is on screen, or its scope is up.
pub(super) fn draws(view: &Gd<Node3D>) -> bool {
    view.is_visible_in_tree() || KEYS.with(|k| scoped(view, k))
}

pub(crate) fn scoped_view(view: &Gd<Node3D>) -> bool {
    KEYS.with(|k| scoped(view, k))
}
fn scoped(view: &Gd<Node3D>, k: &Keys) -> bool {
    if let Some(told) = own(view, IS_SCOPED, &k.is_scoped, &[]) {
        return told.booleanize();
    }
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    if let Some(frame) = held::<crate::view_frame::GSSimViewModelFrame>(view, &k._frame) {
        return crate::view_frame::GSSimViewModelFrame::is_scoped(frame, view.clone());
    }
    let Some(mut frame) = held::<Object>(view, &k._frame) else {
        return false;
    };
    let told = frame.call(&k.is_scoped, &[view.to_variant()]);
    told.booleanize()
}

pub(super) fn charge_fired(ball: &mut Gd<Object>) {
    #[cfg(feature = "world_hold")]
    if CHARGE.extends(ball)
        && CHARGE.own(ball) == 0
        && let Some(mut drawn) =
            held::<crate::weapon_fx::charge::GSSimChargeFx>(ball, &"_drawn".into())
    {
        if let Ok(mut node) = ball.clone().try_cast::<Node>() {
            node.set_process(true)
        }
        drawn.bind_mut().note_fired();
        return;
    }
    ball.call("note_fired", &[]);
}

/// `AwViewModel.note_fired`.
pub(super) fn note_fired(view: &Gd<Node3D>) {
    KEYS.with(|k| {
        if own(view, NOTE_FIRED, &k.note_fired, &[]).is_some() {
            return;
        }
        if let Some(mut ball) = alive::<Object>(view, &k._charge_fx) {
            charge_fired(&mut ball);
        }
    });
}

/// `AwViewModel.flash_scale`: how big a muzzle flash is drawn.
pub(super) fn flash_scale(view: &Gd<Node3D>) -> f64 {
    KEYS.with(|k| {
        if let Some(told) = own(view, FLASH_SCALE, &k.flash_scale, &[]) {
            return if told.is_nil() {
                1.0
            } else {
                crate::game_frame::float(&told)
            };
        }
        if scoped(view, k) {
            let zoom = held::<Object>(view, &k._frame).map_or(1.0, |mut frame| {
                #[cfg(all(feature = "world_hold", feature = "net_history"))]
                if let Ok(frame) = frame
                    .clone()
                    .try_cast::<crate::view_frame::GSSimViewModelFrame>()
                {
                    return crate::view_frame::GSSimViewModelFrame::aim_fov_scale(
                        frame,
                        view.clone(),
                    );
                }
                crate::game_frame::float(&frame.call(&k.aim_fov_scale, &[view.to_variant()]))
            });
            return zoom.clamp(0.1, 1.0);
        }
        let aim = number(view, &k._aim_fraction).clamp(0.0, 1.0);
        1.0 + (AIMED_FLASH - 1.0) * aim * aim * (3.0 - 2.0 * aim)
    })
}

/// `AwViewModel.barrel_node`.
pub(super) fn barrel(view: &Gd<Node3D>) -> Option<Gd<Node3D>> {
    KEYS.with(|k| match own(view, BARREL, &k.barrel_node, &[]) {
        Some(told) => told.try_to::<Option<Gd<Node3D>>>().ok().flatten(),
        None => alive(view, &k._weapon),
    })
}

pub(super) fn replay_muzzle(view: &Gd<Node3D>) -> Transform3D {
    KEYS.with(|k| muzzle(view, k))
}
fn muzzle(view: &Gd<Node3D>, k: &Keys) -> Transform3D {
    let eye = view.get_global_transform();
    match own(view, MUZZLE, &k.muzzle_transform, &[]) {
        Some(told) => told.try_to().unwrap_or(eye),
        None => alive::<Node3D>(view, &k._weapon).map_or(eye, |weapon| {
            let at = weapon.get_global_transform();
            Transform3D::new(at.basis, at * read::<Vector3>(view, &k._muzzle))
        }),
    }
}

fn rig_muzzle(rig: &Gd<Object>, k: &Keys) -> Transform3D {
    let view = alive::<Node3D>(rig, &"_view".into());
    let world = alive::<Node3D>(rig, &"_world".into());
    if let Some(view) = view
        && (world.is_none() || view.is_visible_in_tree())
    {
        return muzzle(&view, k);
    }
    world.map_or(Transform3D::IDENTITY, |world| {
        super::world_shot::model_muzzle(&world)
    })
}

pub(crate) fn follow(call: &Callable) -> Option<Transform3D> {
    let owner = call.object()?;
    let method = call.method_name()?;
    KEYS.with(|k| {
        if method == k.muzzle_transform && call.get_bound_arguments_count() == 0 {
            if let Some(at) = super::zee::shot::follow(&owner) {
                return Some(at);
            }
            if RIG.extends(&owner) && RIG.own(&owner) == 0 {
                return Some(rig_muzzle(&owner, k));
            }
            if VIEW.extends(&owner) {
                return Some(muzzle(&owner.try_cast::<Node3D>().ok()?, k));
            }
            if WORLD.extends(&owner) {
                return Some(super::world_shot::model_muzzle(
                    &owner.try_cast::<Node3D>().ok()?,
                ));
            }
        }
        if method == k._eject_port_of && call.get_bound_arguments_count() == 1 {
            let view = PORT_HOOK.extends(&owner) && PORT_HOOK.own(&owner) == 0;
            let world = WORLD.extends(&owner) && WORLD.own(&owner) & 2 == 0;
            if view || world {
                let model = owner.try_cast::<Node3D>().ok()?;
                let args = call
                    .to_variant()
                    .call("get_bound_arguments", &[])
                    .try_to::<godot::builtin::AnyArray>()
                    .ok()?;
                let id = args.get(0)?.to::<i64>();
                let Some(weapon) = alive::<Node3D>(&model, &k._weapon)
                    .filter(|gun| gun.instance_id().to_i64() == id)
                else {
                    return Some(Transform3D::new(Basis::IDENTITY, Vector3::INF));
                };
                if world {
                    return Some(super::world_shot::model_port(&model, &weapon));
                }
                if let Some(told) = own(&model, EJECT_TRANSFORM, &k.eject_transform, &[]) {
                    return told.try_to().ok();
                }
                let art = held::<Object>(&model, &k._art)?;
                return Some(port(&model, &weapon, &art, k));
            }
        }
        call.call(&[]).try_to().ok()
    })
}

/// Where the shot is drawn from. Through a scope the gun is magnified and off the line of sight, so its muzzle is not
/// where the barrel looks from: the shot starts on the sight line, just ahead of the eye.
pub(super) fn seat(view: &Gd<Node3D>) -> Seat {
    KEYS.with(|k| {
        let eye = view.get_global_transform();
        let muzzle = muzzle(view, k);
        if !scoped(view, k) {
            return Seat::Gun(muzzle);
        }
        let [up, back] = [eye.basis.col_b(), eye.basis.col_c()]
            .map(|axis| axis.try_normalized().unwrap_or(Vector3::ZERO));
        let from = eye.origin - back * 0.6 - up * 0.02;
        Seat::Eye(Transform3D::new(muzzle.basis, from))
    })
}

fn scale(view: &Gd<Node3D>, weapon: Option<&Gd<Node3D>>, k: &Keys) -> f64 {
    match own(view, EJECT_SCALE, &k.eject_scale, &[]) {
        Some(v) if v.is_nil() => 1.0,
        Some(v) => crate::game_frame::float(&v),
        None => stock_scale(weapon),
    }
}
/// How many times life size the weapon in hand is drawn.
fn stock_scale(weapon: Option<&Gd<Node3D>>) -> f64 {
    weapon.filter(|w| w.is_inside_tree()).map_or(1.0, |w| {
        let s = w.get_global_transform().basis.get_scale();
        f64::from(s.x.abs() + s.y.abs() + s.z.abs()) / 3.0
    })
}

/// A magazine leaves the port even on a gun with no spent cases.
/// The case port of the weapon in hand in world space, on the gun's unscaled basis; the view itself with none.
fn stock_port(view: &Gd<Node3D>, weapon: Option<&Gd<Node3D>>, k: &Keys) -> Transform3D {
    let Some(gun) = weapon else {
        return view.get_global_transform();
    };
    let world = gun.get_global_transform();
    let art = held::<Object>(view, &k._art);
    Transform3D::new(
        world.basis.orthonormalized(),
        world * port_local(gun, art.as_ref()),
    )
}
pub(super) fn magazine_port(view: &Gd<Node3D>) -> (Transform3D, f64) {
    KEYS.with(|k| {
        let weapon = alive::<Node3D>(view, &k._weapon);
        let port = match own(view, EJECT_TRANSFORM, &k.eject_transform, &[]) {
            Some(told) => told.to(),
            None => stock_port(view, weapon.as_ref(), k),
        };
        (port, scale(view, weapon.as_ref(), k))
    })
}

/// The case this shot throws; none for a gun that keeps its cases.
pub(super) fn case(view: &Gd<Node3D>) -> Option<Case> {
    KEYS.with(|k| {
        let weapon = alive::<Node3D>(view, &k._weapon);
        let art = held::<Object>(view, &k._art);
        let throws = match own(view, EJECTS, &k.ejects, &[]) {
            Some(told) => told.booleanize(),
            None => weapon.is_some() && art.as_ref().is_some_and(|a| read(a, &k.ejects)),
        };
        if !throws {
            return None;
        }
        let told = |v: Variant| {
            if v.is_nil() {
                1.0
            } else {
                crate::game_frame::float(&v)
            }
        };
        let speed = match own(view, EJECT_SPEED, &k.eject_speed, &[]) {
            Some(v) => told(v),
            None => art.as_ref().map_or(1.0, |a| number(a, &k.eject_speed)),
        };
        let scale = scale(view, weapon.as_ref(), k);
        let follow = match own(view, EJECT_FOLLOW, &k.eject_follow, &[]) {
            Some(v) => v.try_to().unwrap_or_else(|_| Callable::invalid()),
            None => weapon.as_ref().map_or_else(Callable::invalid, |w| {
                Callable::from_object_method(view, &k._eject_port_of)
                    .bind(&[w.instance_id().to_i64().to_variant()])
            }),
        };
        let port = match own(view, EJECT_TRANSFORM, &k.eject_transform, &[]) {
            Some(v) => v.try_to().ok()?,
            None => port(view, weapon.as_ref()?, art.as_ref()?, k),
        };
        Some(Case {
            port,
            speed,
            scale,
            follow,
        })
    })
}

fn measured_port(gun: &Gd<Node3D>, f: Vector3) -> Vector3 {
    let mut stack = vec![(gun.clone().upcast::<Node>(), Transform3D::IDENTITY)];
    let mut bounds = None;
    let mut faces = Vec::new();
    while let Some((node, local)) = stack.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
            && let Some(mesh) = mesh.get_mesh()
        {
            let own = local * mesh.get_aabb();
            bounds = Some(bounds.map_or(own, |old: Aabb| old.merge(own)));
            faces.extend(
                mesh.get_faces()
                    .as_slice()
                    .iter()
                    .map(|point| local * *point),
            );
        }
        for child in node.get_children().iter_shared() {
            let at = child
                .clone()
                .try_cast::<Node3D>()
                .map_or(local, |part| local * part.get_transform());
            stack.push((child, at))
        }
    }
    let Some(bounds) = bounds.filter(|bounds| bounds.size != Vector3::ZERO) else {
        return Vector3::ZERO;
    };
    let right = bounds.position.x + bounds.size.x;
    let port = Vector3::new(
        right * f.x,
        bounds.position.y + bounds.size.y * f.y,
        bounds.position.z + bounds.size.z * f.z,
    );
    let mut geometry = Geometry3D::singleton();
    let mut best = None;
    for step in 0..24 {
        let y = port.y - 0.004 * step as f32;
        let from = Vector3::new(right + 0.1, y, port.z);
        let mut wall = f32::NEG_INFINITY;
        for triangle in faces.chunks_exact(3) {
            let hit = geometry.ray_intersects_triangle(
                from,
                Vector3::LEFT,
                triangle[0],
                triangle[1],
                triangle[2],
            );
            if let Ok(hit) = hit.try_to::<Vector3>() {
                wall = wall.max(hit.x)
            }
        }
        if wall >= 0.009 {
            return Vector3::new(wall, y, port.z);
        }
        if wall > 0.0 && best.is_none() {
            best = Some(Vector3::new(wall, y, port.z))
        }
    }
    best.unwrap_or(port)
}

pub(super) fn port_local(weapon: &Gd<Node3D>, art: Option<&Gd<Object>>) -> Vector3 {
    KEYS.with(|k| {
        let path = art.map_or_else(String::new, |art| {
            read::<GString>(art, &k.model_path).to_string()
        });
        let own = art.map_or(Vector3::ZERO, |art| read::<Vector3>(art, &k.eject_port));
        let at = if own == Vector3::ZERO { PORT } else { own };
        let key = (path, [at.x.to_bits(), at.y.to_bits(), at.z.to_bits()]);
        if let Some(local) = PORTS.with_borrow(|ports| ports.get(&key).copied()) {
            return local;
        }
        let bare = if key.0.is_empty() {
            None
        } else {
            #[cfg(feature = "world_hold")]
            {
                super::model_cache::instance(&GString::from(key.0.as_str()).to_variant(), false)
            }
            #[cfg(not(feature = "world_hold"))]
            {
                None
            }
        };
        let local = measured_port(bare.as_ref().unwrap_or(weapon), at);
        if let Some(bare) = bare {
            bare.free();
            PORTS.with_borrow_mut(|ports| ports.insert(key, local));
        }
        local
    })
}

fn port(_view: &Gd<Node3D>, weapon: &Gd<Node3D>, art: &Gd<Object>, _k: &Keys) -> Transform3D {
    let world = weapon.get_global_transform();
    Transform3D::new(
        world.basis.orthonormalized(),
        world * port_local(weapon, Some(art)),
    )
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn eject_local(weapon: Gd<Node3D>, art: Option<Gd<Object>>) -> Vector3 {
        port_local(&weapon, art.as_ref())
    }
    /// `AwViewModelCore.eject_transform`.
    #[func]
    fn view_eject_transform(view: Gd<Node3D>) -> Transform3D {
        KEYS.with(|k| stock_port(&view, alive::<Node3D>(&view, &k._weapon).as_ref(), k))
    }
    /// `AwViewModelCore.eject_scale`.
    #[func]
    fn view_eject_scale(view: Gd<Node3D>) -> f64 {
        KEYS.with(|k| stock_scale(alive::<Node3D>(&view, &k._weapon).as_ref()))
    }
    /// The port of the gun whose id is `gun` as a case leaves it; a non-finite origin once another is in hand.
    #[func]
    fn eject_port_of(view: Gd<Node3D>, gun: i64) -> Transform3D {
        KEYS.with(|k| {
            let weapon = alive::<Node3D>(&view, &k._weapon);
            if weapon.as_ref().map(|w| w.instance_id().to_i64()) != Some(gun) {
                return Transform3D::new(Basis::IDENTITY, Vector3::splat(f32::INFINITY));
            }
            match own(&view, EJECT_TRANSFORM, &k.eject_transform, &[]) {
                Some(told) => told.to(),
                None => stock_port(&view, weapon.as_ref(), k),
            }
        })
    }
    #[func]
    fn muzzle_transform(rig: Gd<Object>) -> Transform3D {
        KEYS.with(|k| rig_muzzle(&rig, k))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slide_is_home_before_the_next_round() {
        assert_eq!(cycle(true, 0.2, 0.1), (0.0, 0.1 * 0.8));
        assert_eq!(cycle(true, 0.01, 0.1), (0.0, 0.03));
    }

    #[test]
    fn a_bolt_waits_out_the_recoil_first() {
        let (wait, len) = cycle(false, 0.7, 1.4);
        assert_eq!((wait, len), (CYCLE_WAIT, 0.7));
        assert_eq!(cycle(false, 0.7, 0.0).0, CYCLE_WAIT);
    }
}
