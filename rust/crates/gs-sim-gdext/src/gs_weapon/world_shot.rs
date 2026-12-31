//! What a watcher sees of somebody else firing: the held gun kicks, and its flash, tracer, report and spent case leave
//! it, once per shot. A world model that replaces one of these answers for itself.

use super::record::{self, Parts};
use crate::names::{alive, held, names, read, read_dict, write};
use crate::shot_frame::GSSimShotFrame;
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

const HOOKS: &[&str] = &[
    "on_fired",
    "on_fired_at",
    "shot_transform",
    "muzzle_transform",
    "eject_transform",
];
const ON_FIRED: u32 = 1;
const ON_FIRED_AT: u32 = 2;
const SHOT_TRANSFORM: u32 = 4;
const MUZZLE: u32 = 8;
const EJECT_TRANSFORM: u32 = 16;
static MODEL: Stock = Stock::new("aw_world_model.gd", HOOKS);
static ACTION: Stock = Stock::new(
    "aw_world_model.gd",
    &[
        "swing",
        "throw",
        "_start_action",
        "_ask_release",
        "_person",
        "_walk_for_carrier_fx",
        "carry_class",
    ],
);
static FX: Stock = Stock::new("aw_weapon_rig.gd", &["shot_fx"]);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["draws_shots"]);

const MODELS: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
/// `AwWeaponNet`'s kind numbers.
const SHOT: i64 = 1;
const SWING: i64 = 2;
const THROW: i64 = 5;
/// `AwWorldModel.RECOIL_SHARE` of a kick, in metres, and the most it adds up to.
const KICK: f64 = 0.008 * 0.35;
const KICK_MAX: f64 = 0.08;
/// How many parents up the person holding the gun may be.
const PERSON_DEPTH: usize = 10;

names!(Keys {
    on_fired,
    on_fired_at,
    shot_transform,
    muzzle_transform,
    eject_transform,
    _shot_eye,
    _shot_aim,
    aim_muzzle_reach,
    aim_muzzle_ahead,
    aim_converge,
    _holder,
    _weapon,
    _art,
    _id,
    _dressed,
    _fitting,
    _eject_local,
    _eject_port_of,
    _charge_fx,
    _last_charge,
    note_fired,
    effects,
    _seated,
    _seated_in,
    _kick,
    _wake,
    swing,
    set_hold,
    set_support_grip,
    throw,
    bashed,
    fired,
    set_class,
    carry,
    carry_class,
    person_cache,
    person_carry,
    _owner_ok,
    _owner_cache,
    _person_grips,
    _carry_seen,
    _carry_seen_ok,
    rig_epoch,
    _draws_own,
    _draws_own_epoch,
    _draws_own_rig,
    _walk_for_carrier_fx,
    draws_shots,
    _fx,
    _view,
    _shot_fx,
    _frame,
    sounds,
    suppressed,
    report_scale,
    flash_hidden,
    barrel_node,
    carrier,
    model_path,
    model_forward,
    muzzle_distance,
    muzzle_offset,
    reach,
    ejects,
    eject_speed,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    /// A model's path and forward axis to how far its mesh reaches along it.
    static LENGTHS: RefCell<HashMap<(String, [u32; 3]), f64>> = RefCell::default();
}

/// `on_fired` of [param model]: a use of [param kind], its effects drawn from this hand when [param shown].
pub(crate) fn fired(model: &mut Gd<Node3D>, recoil: Vector2, kind: i64, shown: bool) {
    KEYS.with(|k| {
        if super::zee::world(model.upcast_ref(), 1) {
            super::zee::shot::fired(model, recoil, kind, shown);
            return;
        }
        if MODEL.extends(model) && MODEL.own(model) & ON_FIRED == 0 {
            stock_fired(model, recoil, kind, shown, k);
            return;
        }
        let args = [recoil.to_variant(), kind.to_variant(), shown.to_variant()];
        model.call(&k.on_fired, &args);
    });
}

/// `on_fired_at` of [param model]: the shot flies to where the carrier looks.
pub(crate) fn fired_at(
    model: &mut Gd<Node3D>,
    recoil: Vector2,
    kind: i64,
    eye: Vector3,
    aim: Vector3,
) {
    if MODEL.extends(model) && MODEL.own(model) & ON_FIRED_AT == 0 {
        aimed(model, recoil, kind, eye, aim);
        return;
    }
    KEYS.with(|k| {
        let args = [
            recoil.to_variant(),
            kind.to_variant(),
            eye.to_variant(),
            aim.to_variant(),
        ];
        model.call(&k.on_fired_at, &args);
    });
}

/// The stock `on_fired`, for the model's own method.
pub(super) fn stock(model: &mut Gd<Node3D>, recoil: Vector2, kind: i64, shown: bool) {
    KEYS.with(|k| stock_fired(model, recoil, kind, shown, k));
}

/// The stock `on_fired_at`.
pub(super) fn aimed(
    model: &mut Gd<Node3D>,
    recoil: Vector2,
    kind: i64,
    eye: Vector3,
    aim: Vector3,
) {
    KEYS.with(|k| {
        if eye.is_finite() && aim.is_finite() {
            write(model, &k._shot_eye, eye);
            write(model, &k._shot_aim, aim);
        }
        fired(model, recoil, kind, true);
        write(model, &k._shot_aim, Vector3::ZERO);
    });
}

/// The stock `shot_transform`.
pub(super) fn line(model: &Gd<Node3D>) -> Transform3D {
    KEYS.with(|k| stock_shot(model, muzzle(model, k), k))
}

pub(super) fn model_muzzle(model: &Gd<Node3D>) -> Transform3D {
    KEYS.with(|k| muzzle(model, k))
}
pub(super) fn model_port(model: &Gd<Node3D>, weapon: &Gd<Node3D>) -> Transform3D {
    KEYS.with(|k| port(model, weapon, k))
}

/// The stock `muzzle_transform`.
pub(super) fn mouth(model: &Gd<Node3D>) -> Transform3D {
    KEYS.with(|k| stock_muzzle(model, k))
}

fn number(of: &Gd<impl Inherits<Object>>, name: &StringName) -> f64 {
    crate::game_frame::float(&of.upcast_ref().get(name))
}

/// The answer of a model that replaces [param hook]; none for the stock one.
fn own(model: &Gd<Node3D>, hook: u32, name: &StringName) -> Option<Transform3D> {
    if MODEL.own(model) & hook == 0 {
        return None;
    }
    model.clone().call(name, &[]).try_to().ok()
}

fn stock_fired(model: &mut Gd<Node3D>, recoil: Vector2, kind: i64, shown: bool, k: &Keys) {
    if !recoil.x.is_finite() {
        return;
    }
    match kind {
        SWING => {
            // A gun a carry holds is driven by the carry's bash, hands and all: the model's own swing on top turned it
            // out of them.
            let mut carry = person_carry(model, k).filter(|c| c.has_method(&k.bashed));
            if carry.is_some() && !has_carry_class(model, k) {
                carry = None;
            }
            match carry {
                Some(mut carry) => {
                    #[cfg(feature = "world_hold")]
                    super::aw_hold::fire(&mut carry, true);
                    #[cfg(not(feature = "world_hold"))]
                    carry.call(&k.bashed, &[]);
                }
                None => world_action(model, false, k),
            };
        }
        THROW => {
            world_action(model, true, k);
        }
        _ => {
            write(model, &k._seated_in, false);
            if let Some(mut round) = alive::<Node3D>(model, &k._seated) {
                round.set_visible(false);
            }
            if let Some(mut carry) = person_carry(model, k) {
                #[cfg(feature = "world_hold")]
                super::aw_hold::fire(&mut carry, false);
                #[cfg(not(feature = "world_hold"))]
                carry.call(&k.fired, &[]);
            } else {
                wake(model, k);
                let kick = number(model, &k._kick) + f64::from(recoil.x) * KICK;
                write(model, &k._kick, kick.min(KICK_MAX));
            }
        }
    }
    if shown
        && read::<bool>(model, &k.effects)
        && model.is_inside_tree()
        && !carrier_draws(model, k)
    {
        draw(model, kind, k);
    }
}

fn has_carry_class(model: &Gd<Node3D>, k: &Keys) -> bool {
    let art = model.get(&k._art);
    if ACTION.own(model) & 64 != 0 {
        return !model.clone().call(&k.carry_class, &[art]).is_nil();
    }
    art.try_to::<Gd<Object>>().is_ok_and(|art| {
        !matches!(
            art.get("pose").stringify().to_string().as_str(),
            "melee" | "thrown"
        )
    })
}

fn wake(model: &mut Gd<Node3D>, _k: &Keys) {
    #[cfg(feature = "world_hold")]
    crate::aw_world_ticks::lost(model);
    #[cfg(not(feature = "world_hold"))]
    model.call(&_k._wake, &[]);
}

fn world_action(model: &mut Gd<Node3D>, throwing: bool, k: &Keys) {
    let hook = if throwing { 30 } else { 5 };
    let method = if throwing { &k.throw } else { &k.swing };
    if !ACTION.extends(model) || ACTION.own(model) & hook != 0 {
        model.call(method, &[]);
        return;
    }
    let Some(script) = model.get_script() else {
        return;
    };
    let constants = script.get_script_constant_map();
    let lob = throwing
        && held::<Object>(model, &k._art)
            .is_some_and(|art| art.get("pose").stringify().to_string() == "thrown");
    let (table, seconds) = if lob {
        ("LOB_KEYS", "LOB_SECONDS")
    } else if throwing {
        ("THROW_KEYS", "THROW_SECONDS")
    } else {
        ("SWING_KEYS", "SWING_SECONDS")
    };
    let Some(keys) = constants
        .get(table)
        .and_then(|v| v.try_to::<VarArray>().ok())
    else {
        model.call(method, &[]);
        return;
    };
    let seconds = constants.at(seconds).to::<f64>();
    let mut rows = Vec::with_capacity(keys.len() * 7);
    for row in keys.iter_shared() {
        let row = row.to::<VarArray>();
        let pos = row.at(1).to::<Vector3>();
        let rot = row.at(2).to::<Vector3>();
        rows.extend([
            row.at(0).to::<f64>(),
            f64::from(pos.x),
            f64::from(pos.y),
            f64::from(pos.z),
            f64::from(rot.x),
            f64::from(rot.y),
            f64::from(rot.z),
        ]);
    }
    let keys = PackedFloat64Array::from(rows.as_slice());
    model.set("_action_keys_native", &keys.to_variant());
    let release = if lob { 0.1 } else { 0.36 };
    let back = if lob { 0.72 } else { 0.9 };
    let scale = if lob { 0.35 } else { 1.0 };
    #[cfg(feature = "world_hold")]
    let awake = held::<Object>(model, &"_awake_by".into()).and_then(|owner| {
        owner
            .get("awake")
            .try_to::<Gd<crate::world_awake::GSSimWorldAwake>>()
            .ok()
    });
    #[cfg(feature = "world_hold")]
    if let Some(mut awake) = awake {
        let slot = model.get("_awake_slot").to::<i64>();
        awake.bind_mut().start_action(slot, keys, seconds, throwing);
        if lob {
            awake.bind_mut().set_throw(slot, release, back, scale)
        }
    } else {
        wake(model, k)
    }
    #[cfg(not(feature = "world_hold"))]
    wake(model, k);
    write(model, &"_action_seconds".into(), seconds);
    write(model, &"_action_hides".into(), throwing);
    write(model, &"_action_release".into(), release);
    write(model, &"_action_back".into(), back);
    write(model, &"_action_back_scale".into(), scale);
    write(model, &"_action".into(), 0.0f64);
    write(model, &k._kick, 0.0f64);
    if throwing && let Some(mut person) = person(model, told(Some(&script), &k.person_cache), k) {
        if lob && person.has_method("throw_release") {
            person.call("throw_release", &[]);
        } else {
            person.call("swing", &vslice![StringName::from("slash")]);
        }
    }
}

fn walk_for_fx(model: &mut Gd<Node3D>, k: &Keys) -> bool {
    if ACTION.own(model) & 32 != 0 {
        return model.call(&k._walk_for_carrier_fx, &[]).booleanize();
    }
    model.set(&k._draws_own_rig, &Variant::nil());
    let mut at = model.get_parent();
    for _ in 0..8 {
        let Some(node) = at else { break };
        for mut child in node.get_children().iter_shared() {
            let fx = if FX.extends(&child) && FX.own(&child) == 0 {
                child.get(&k._fx)
            } else if child.has_method("shot_fx") {
                child.call("shot_fx", &[])
            } else {
                continue;
            };
            if !fx.is_nil() {
                write(model, &k._draws_own_rig, child);
                return true;
            }
        }
        at = node.get_parent();
    }
    false
}

fn told(script: Option<&Gd<Script>>, name: &StringName) -> bool {
    script.is_some_and(|s| s.get(name).booleanize())
}

/// `_person`: the nearest node above the gun that swings and holds, kept until the gun moves.
fn person(model: &mut Gd<Node3D>, cached: bool, k: &Keys) -> Option<Gd<Object>> {
    if let Some(known) = alive::<Object>(model, &k._owner_cache) {
        if cached && read::<bool>(model, &k._owner_ok) {
            return Some(known);
        }
        let node = known.clone().try_cast::<Node>().ok();
        if node.is_some_and(|n| n.is_ancestor_of(&*model)) {
            write(model, &k._owner_ok, true);
            return Some(known);
        }
    }
    let mut at = model.get_parent();
    for _ in 0..PERSON_DEPTH {
        let Some(node) = at else {
            break;
        };
        if node.has_method(&k.swing) && node.has_method(&k.set_hold) {
            let grips = node.has_method(&k.set_support_grip);
            write(model, &k._owner_cache, node.clone());
            write(model, &k._owner_ok, true);
            write(model, &k._person_grips, grips);
            return Some(node.upcast());
        }
        at = node.get_parent();
    }
    model.set(&k._owner_cache, &Variant::nil());
    write(model, &k._owner_ok, false);
    None
}

/// `_person_carry`: the person's own carry of the gun, when it has one that takes a shot.
fn person_carry(model: &mut Gd<Node3D>, k: &Keys) -> Option<Gd<Object>> {
    let script = model.get_script();
    let cached = told(script.as_ref(), &k.person_cache);
    let person = person(model, cached, k)?;
    if !told(script.as_ref(), &k.person_carry) {
        return None;
    }
    let carry = alive::<Object>(&person, &k.carry)?;
    let seen = alive::<Object>(model, &k._carry_seen);
    if !cached || seen.map(|s| s.instance_id()) != Some(carry.instance_id()) {
        let takes = carry.has_method(&k.fired) && carry.has_method(&k.set_class);
        write(model, &k._carry_seen, carry.clone());
        write(model, &k._carry_seen_ok, takes);
    }
    read::<bool>(model, &k._carry_seen_ok).then_some(carry)
}

/// `_carrier_draws_its_own`: the carrier's own first-person rig is on this machine and drew the shot already.
fn carrier_draws(model: &mut Gd<Node3D>, k: &Keys) -> bool {
    let epoch = model
        .get_script()
        .map_or(0, |s| read::<i64>(&s, &k.rig_epoch));
    if read::<i64>(model, &k._draws_own_epoch) != epoch {
        let found = walk_for_fx(model, k);
        write(model, &k._draws_own, found);
        write(model, &k._draws_own_epoch, epoch);
    }
    if !read::<bool>(model, &k._draws_own) {
        return false;
    }
    match alive::<Object>(model, &k._draws_own_rig) {
        Some(rig) if RIG.extends(&rig) && RIG.own(&rig) == 0 => {
            let fx = alive::<Object>(&rig, &k._fx);
            let view = alive::<Node3D>(&rig, &k._view).filter(|_| fx.is_some());
            view.is_some_and(|v| super::view_shot::draws(&v)) || !model.is_visible_in_tree()
        }
        Some(mut rig) if rig.has_method(&k.draws_shots) => {
            rig.call(&k.draws_shots, &[]).booleanize() || !model.is_visible_in_tree()
        }
        _ => true,
    }
}

/// `_shot_fx`: the model's effects, built by the script at its first shot.
fn effects(model: &mut Gd<Node3D>, k: &Keys) -> Option<Gd<Node3D>> {
    if let Some(mut fx) = alive::<Node3D>(model, &k._fx) {
        fx.set(&k.sounds, &model.get(&k.sounds));
        return Some(fx);
    }
    #[cfg(feature = "world_hold")]
    {
        super::aw_hold::shot(model)
    }
    #[cfg(not(feature = "world_hold"))]
    {
        model.call(&k._shot_fx, &[]).try_to().ok()
    }
}

pub(crate) fn world_fx(model: &mut Gd<Node3D>) -> Option<Gd<Node3D>> {
    KEYS.with(|k| effects(model, k))
}

/// The flash, tracer, report and spent case, from the gun in this hand.
fn draw(model: &mut Gd<Node3D>, kind: i64, k: &Keys) {
    if let Some(mut ball) = alive::<Object>(model, &k._charge_fx) {
        super::view_shot::charge_fired(&mut ball);
    }
    let muzzle = muzzle(model, k);
    let shot = own(model, SHOT_TRANSFORM, &k.shot_transform)
        .unwrap_or_else(|| stock_shot(model, muzzle, k));
    let Some(mut fx) = effects(model, k) else {
        return;
    };
    let fitting = held::<Object>(model, &k._fitting);
    let parts = fitting.map_or(record::BARE, |f| record::parts_of(&f));
    let weapon = alive::<Node3D>(model, &k._weapon);
    dress(model, &mut fx, parts, weapon.as_ref(), k);
    let Some(mut frame) = held::<GSSimShotFrame>(&fx, &k._frame) else {
        return;
    };
    // The flash rides the barrel: the carry raises and kicks the gun after this, which left the flash under it. Not for
    // a shot drawn from ahead of the eye.
    let follow = if shot.origin.distance_squared_to(muzzle.origin) < 1e-10 {
        Callable::from_object_method(&*model, &k.muzzle_transform)
    } else {
        Callable::invalid()
    };
    let id = read::<StringName>(model, &k._id);
    GSSimShotFrame::use_seen(
        frame.clone(),
        fx.clone(),
        kind,
        shot,
        -shot.basis.col_c(),
        id.clone(),
        number(model, &k._last_charge),
        follow,
    );
    let (Some(weapon), Some(art)) = (weapon, held::<Object>(model, &k._art)) else {
        return;
    };
    if kind != SHOT || !read::<bool>(&art, &k.ejects) {
        return;
    }
    let size = weapon.get_global_transform().basis.get_scale();
    GSSimShotFrame::eject(
        frame.clone(),
        fx.clone(),
        port(model, &weapon, k),
        record::profile(&mut frame, &fx, &id),
        number(&art, &k.eject_speed),
        f64::from(size.x.abs() + size.y.abs() + size.z.abs()) / 3.0,
        Callable::from_object_method(&*model, &k._eject_port_of)
            .bind(&[weapon.instance_id().to_i64().to_variant()]),
    );
}

/// Tells the effects whose gun the shot leaves and what is on it.
fn dress(
    model: &Gd<Node3D>,
    fx: &mut Gd<Node3D>,
    parts: Parts,
    weapon: Option<&Gd<Node3D>>,
    k: &Keys,
) {
    write(fx, &k.suppressed, parts.suppressed);
    write(fx, &k.report_scale, parts.report);
    write(fx, &k.flash_hidden, parts.hidden);
    let barrel = weapon.filter(|_| model.is_visible_in_tree());
    fx.set(&k.barrel_node, &barrel.cloned().to_variant());
    fx.set(&k.carrier, &weapon.cloned().to_variant());
}

/// Looks along [param dir], unscaled.
fn along(dir: Vector3, from: Vector3) -> Transform3D {
    let up = if dir.y.abs() < 0.98 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    Transform3D::new(Basis::looking_at_ex(dir).up(up).done(), from)
}

/// Where the flash and tracer start and fly (-Z): from the drawn muzzle toward the point the carrier aims at, or from
/// ahead of the eye when the gun is not placed yet.
fn stock_shot(model: &Gd<Node3D>, muzzle: Transform3D, k: &Keys) -> Transform3D {
    let Some(aim) = read::<Vector3>(model, &k._shot_aim).try_normalized() else {
        return muzzle;
    };
    let eye = read::<Vector3>(model, &k._shot_eye);
    let from = muzzle.origin;
    // Judged at the grip, not the muzzle: a long hip-held gun's muzzle is over a metre from the eye while drawn right
    // there. A hand mid swap at the origin is far at the grip too.
    let grip = alive::<Node3D>(model, &k._holder)
        .filter(|holder| holder.is_inside_tree())
        .map_or(from, |holder| holder.get_global_position());
    let far = f64::from(grip.distance_to(eye)) > number(model, &k.aim_muzzle_reach);
    if !from.is_finite() || !grip.is_finite() || far {
        return along(aim, eye + aim * number(model, &k.aim_muzzle_ahead) as f32);
    }
    let to = eye + aim * number(model, &k.aim_converge) as f32 - from;
    let ahead = to.dot(aim) > 0.0;
    let dir = to.try_normalized().filter(|_| ahead).unwrap_or(aim);
    along(dir, from)
}

fn muzzle(model: &Gd<Node3D>, k: &Keys) -> Transform3D {
    own(model, MUZZLE, &k.muzzle_transform).unwrap_or_else(|| stock_muzzle(model, k))
}

fn stock_muzzle(model: &Gd<Node3D>, k: &Keys) -> Transform3D {
    let (Some(weapon), Some(art)) = (
        alive::<Node3D>(model, &k._weapon),
        held::<Object>(model, &k._art),
    ) else {
        return model.get_global_transform();
    };
    let forward = read::<Vector3>(&art, &k.model_forward);
    let axis = forward.try_normalized().unwrap_or(Vector3::ZERO);
    let mut distance = number(&art, &k.muzzle_distance);
    if distance <= 0.0 {
        distance = length(&art, forward, k);
    }
    let fitted = read_dict(model, &k._dressed).get(&k.reach);
    let distance = distance.max(fitted.map_or(0.0, |r| crate::game_frame::float(&r)));
    let local = axis * distance as f32 + read::<Vector3>(&art, &k.muzzle_offset);
    let world = weapon.get_global_transform();
    let at = world * local;
    // Down the barrel, unscaled: the weapon's own basis is its model's, scaled by the fit and rarely -Z ahead.
    match (world.basis * forward).try_normalized() {
        Some(dir) => along(dir, at),
        None => Transform3D::new(Basis::IDENTITY, at),
    }
}

/// `AwModelCache.muzzle_distance`, measured by the script once per model.
pub(super) fn local_muzzle(model: &Gd<Node3D>, art: &Gd<Object>) -> Vector3 {
    KEYS.with(|k| {
        let forward = art.get("model_forward").to::<Vector3>();
        let distance = art.get("muzzle_distance").to::<f64>();
        let distance = if distance > 0.0 {
            distance
        } else {
            length(art, forward, k)
        };
        let reach = model
            .get("_dressed")
            .to::<VarDictionary>()
            .get("reach")
            .map_or(0.0, |v| v.to::<f64>());
        forward.normalized_or_zero() * distance.max(reach) as f32
            + art.get("muzzle_offset").to::<Vector3>()
    })
}

pub(super) fn barrel_length(art: &Gd<Object>, forward: Vector3) -> f64 {
    KEYS.with(|k| length(art, forward, k))
}
fn length(art: &Gd<Object>, forward: Vector3, k: &Keys) -> f64 {
    let path = read::<GString>(art, &k.model_path);
    let axis = forward.to_array().map(f32::to_bits);
    let key = (path.to_string(), axis);
    if let Some(known) = LENGTHS.with_borrow(|lengths| lengths.get(&key).copied()) {
        return known;
    }
    let Ok(mut models) = try_load::<Script>(MODELS) else {
        return 0.0;
    };
    let bounds = models
        .get("_bounds")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|map| map.get(&path));
    let found = if let Some(bounds) = bounds.and_then(|v| v.try_to::<Aabb>().ok()) {
        let axis = forward.try_normalized().unwrap_or(Vector3::ZERO);
        let extent = Vector3::new(
            if axis.x > 0.0 { bounds.size.x } else { 0.0 },
            if axis.y > 0.0 { bounds.size.y } else { 0.0 },
            if axis.z > 0.0 { bounds.size.z } else { 0.0 },
        );
        f64::from((bounds.position + extent).dot(axis).max(0.0))
    } else {
        let asked = [path.to_variant(), forward.to_variant()];
        crate::game_frame::float(&models.call(&k.muzzle_distance, &asked))
    };
    if found > 0.0 {
        LENGTHS.with_borrow_mut(|lengths| lengths.insert(key, found));
    }
    found
}

/// `eject_transform`: the script measures a model's port the first time.
fn port(model: &Gd<Node3D>, weapon: &Gd<Node3D>, k: &Keys) -> Transform3D {
    let world = weapon.get_global_transform();
    if let Some(told) = own(model, EJECT_TRANSFORM, &k.eject_transform) {
        return told;
    }
    let mut local = read::<Vector3>(model, &k._eject_local);
    if !local.is_finite() {
        let art = held::<Object>(model, &k._art);
        local = super::view_shot::port_local(weapon, art.as_ref());
        write(&mut model.clone(), &k._eject_local, local);
    }
    Transform3D::new(world.basis.orthonormalized(), world * local)
}
