//! `GSSimRigTurn`: the tick of one weapon rig: where the shot leaves from, the sights, the arsenal, the bash and the
//! bookkeeping around them.

use super::rig::{self, ATTACK, Keys as RigKeys, Lane, Rig, aim_row, entry};
use super::{arsenal, idle_for, outcome, turn};
use crate::gun_wall::{Gun, Stops, Tools, number, numbers};
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::world_hold::{gt, v3, xf};
use godot::builtin::{AnyArray, EulerOrder, Rid};
use godot::classes::{CollisionObject3D, Node3D};
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::time::Instant;

/// `GSWeaponCommand.BUTTON_ALT`, `BUTTON_AIM`, `BUTTON_FIRE_MODE`.
const ALT: i64 = 2;
const AIM: i64 = 256;
const FIRE_MODE: i64 = 4096;
/// Seconds to the sights for a weapon without art.
const NO_ART_AIM_TIME: f64 = 0.16;
/// The most class presets kept before they are read again.
const PRESETS: usize = 4096;

static ROW_HOOKS: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["idle_tick_row", "cooling_tick_row"],
);
const BASH_HOOKS: &[&str] = &[
    "for_def",
    "use",
    "_use",
    "_strike_type",
    "_shot_id",
    "cooldown_for",
];
static BASH: Stock = Stock::new("aw_weapon_bash.gd", BASH_HOOKS);
static ZEE_BASH: Stock = Stock::new("zee_weapon_bash.gd", BASH_HOOKS);
static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);

names!(Keys {
    _player, _fx, _bash, _bash_ready_tick, _reload_started, _drive_strafe, _outcome_class, _slots, _reloading,
    _next_use_tick, _previous_command, _ads_move, _ads_progress, _aim_ticks, allow_bash, bash_damage, bashed, ads_button,
    ads_rules, authority, _sprint_rotation, pose,
    collision_mask, wall_shot_mask, wall_extra_mask, tick_rate, tick, sprinting, sprint_shot_follows_barrel,
    sprint_blocks_aim, origin, direction, speed, extra, strafe, id, params, tuning, buttons, sprint_rotation, aim_enabled,
    aim_time, aim_scoped, hip_muzzle, fitting_ref, is_idle_for, is_cooling_for, idle_tick_row,
    cooling_tick_row, for_def, cancel_reload, cooldown_ticks, used, kind, shot, shots,
    quickscope, ads_progress, accuracy_class, disabled,
    spread, spread_moving, spread_airborne, bloom, recoil_pitch, recoil_yaw, spread_aim, spread_hip, recoil_aim,
    use_it = "use",
});

thread_local! {
    static KEYS: Keys = Keys::default();
    static TOOLS: RefCell<Option<Tools>> = const { RefCell::new(None) };
    /// Def instance and its class text to the class's `spread_aim`, `spread_hip` and `recoil_aim`.
    static PRESET: RefCell<HashMap<(i64, String), Vector3>> = RefCell::default();
}

/// The parts of a rig's tick, in the order of the rig script's `PHASES`.
#[derive(Clone, Copy)]
enum Part {
    IdlePre,
    IdleArsenal,
    Aim,
    Arsenal,
    Use,
    Bash,
    Present,
    Copy,
}

static US: [AtomicI64; 8] = [const { AtomicI64::new(0) }; 8];
static CALLS: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];

/// A clock that runs only while the script's `phase_timers` is on.
struct Clock(Option<Instant>);

impl Clock {
    fn new(on: bool) -> Self {
        Self(on.then(Instant::now))
    }

    fn count(&self, full: bool) {
        if self.0.is_some() {
            CALLS[usize::from(full)].fetch_add(1, Relaxed);
        }
    }

    fn lap(&mut self, part: Part) {
        let Some(since) = &mut self.0 else { return };
        let now = Instant::now();
        let us = i64::try_from(now.duration_since(*since).as_micros()).unwrap_or(0);
        US[part as usize].fetch_add(us, Relaxed);
        *since = now;
    }
}

/// One weapon's numbers from the aim rules' `aim_row_for`.
struct Ads {
    enabled: bool,
    /// 0 = the art's.
    aim_time: f64,
    move_speed: f64,
    spread: f64,
    recoil: f64,
    fire_min: f64,
    view_scale: f64,
    wall_shot: bool,
    wall: VarDictionary,
}

fn ads(rules: &Gd<Object>, id: &Variant) -> Option<Ads> {
    let row = super::ads::aim_row(rules, &id.try_to::<StringName>().ok()?)
        .try_to::<AnyArray>()
        .ok()?;
    let n = row.get(0)?.try_to::<PackedFloat64Array>().ok()?;
    let &[
        enabled,
        aim_time,
        move_speed,
        spread,
        recoil,
        fire_min,
        view_scale,
        wall_shot,
    ] = n.as_slice()
    else {
        return None;
    };
    Some(Ads {
        enabled: enabled != 0.0,
        aim_time,
        move_speed,
        spread,
        recoil,
        fire_min,
        view_scale,
        wall_shot: wall_shot != 0.0,
        wall: row.get(1)?.try_to::<VarDictionary>().unwrap_or_default(),
    })
}

/// A basis looking along `direction` with an up never colinear with it; identity for a zero or non-finite direction.
fn look(direction: Vector3) -> Basis {
    if !direction.is_finite() || direction.length_squared() < 0.000_001 {
        return Basis::IDENTITY;
    }
    let dir = direction.normalized();
    let up = if dir.dot(Vector3::UP).abs() < 0.999 {
        Vector3::UP
    } else {
        Vector3::FORWARD
    };
    let z = -dir;
    let x = up.cross(z).normalized();
    Basis::from_cols(x, z.cross(x), z)
}

fn lerp(from: f64, to: f64, by: f64) -> f64 {
    from + (to - from) * by
}

/// What a tick reads of the weapon in hand, each at most once.
struct Held<'a> {
    def: Option<Gd<Object>>,
    rules: Option<Gd<Object>>,
    ads: Option<Option<Ads>>,
    art: Option<Option<Gd<Object>>>,
    k: &'a Keys,
}

impl<'a> Held<'a> {
    fn new(rig: &Rig, k: &'a Keys) -> Self {
        let def = in_hand(&rig.a);
        let rules = held::<Object>(&rig.me, &k.ads_rules);
        Self {
            def,
            rules,
            ads: None,
            art: None,
            k,
        }
    }

    fn ads(&mut self) -> Option<&Ads> {
        let (def, rules, k) = (&self.def, &self.rules, self.k);
        self.ads
            .get_or_insert_with(|| ads(rules.as_ref()?, &def.as_ref()?.get(&k.id)))
            .as_ref()
    }

    fn art(&mut self, rig: &Rig) -> Option<Gd<Object>> {
        let k = self.k;
        self.art
            .get_or_insert_with(|| {
                if rig.aw {
                    return super::aw_view::current_art(&rig.me, self.def.as_ref());
                }
                super::zee::art(&rig.me, self.def.as_ref())
            })
            .clone()
    }
}

fn in_hand(arsenal: &Gd<Object>) -> Option<Gd<Object>> {
    turn::with(arsenal.clone(), |t| t.hand().map(|hand| hand.def))
}

fn switching(rig: &Rig, keys: &RigKeys) -> bool {
    read::<i64>(&rig.a, &keys._switch_done_tick) >= 0
}

/// Turns the context's direction to where the sprint carry points the barrel (from the art, so a server and a replay
/// agree). The origin stays the eye.
fn sprint_barrel(rig: &mut Rig, ctx: &mut Gd<Object>, hand: &mut Held, k: &Keys) {
    if !read::<bool>(ctx, &k.sprinting) || !read::<bool>(ctx, &k.sprint_shot_follows_barrel) {
        return;
    }
    let direction = read::<Vector3>(ctx, &k.direction);
    if direction.dot(Vector3::UP).abs() > 0.999 {
        return;
    }
    let Some(art) = hand.art(rig) else { return };
    let mut degrees = read::<Vector3>(&art, &k.sprint_rotation);
    if !degrees.is_finite() {
        degrees = if rig.stock_sprint_rotation() {
            let pose = art.get(&k.pose).to_string();
            if rig.aw {
                super::rig_hooks::sprint_carry(&pose).1
            } else {
                super::zee::sprint(&pose).1
            }
        } else {
            rig.me
                .call(&k._sprint_rotation, &[art.to_variant()])
                .try_to()
                .unwrap_or_default()
        };
    }
    let radians = Vector3::new(
        degrees.x.to_radians(),
        degrees.y.to_radians(),
        degrees.z.to_radians(),
    );
    let turned = Basis::from_euler(EulerOrder::YXZ, radians) * Vector3::FORWARD;
    write(ctx, &k.direction, (look(direction) * turned).normalized());
}

/// Whether this tick hands the direction to nobody: no sights, no bash, and an arsenal only counting its cadence down.
fn unread(rig: &Rig, command: &Gd<Object>, ctx: &Gd<Object>, k: &Keys, keys: &RigKeys) -> bool {
    let buttons = read::<i64>(command, &k.buttons);
    buttons & (AIM | ALT | FIRE_MODE) == 0
        && buttons & ATTACK != 0
        && read::<i64>(ctx, &k.tick) < read::<i64>(&rig.a, &k._next_use_tick)
        && !switching(rig, keys)
        && idle_for::cooling(&rig.a, command, ctx).unwrap_or_else(|| {
            rig.a
                .clone()
                .call(&k.is_cooling_for, &[command.to_variant(), ctx.to_variant()])
                .booleanize()
        })
}

/// The held gun as a wall meets it.
struct Barrel<'a> {
    art: &'a Gd<Object>,
    wall: &'a VarDictionary,
    view_scale: f64,
    speed: f64,
    aim: f64,
    strafe: f64,
    bound: bool,
}

/// The rotation (view space) a wall puts on the held gun's barrel for `eye`, `None` for a gun no wall turns.
fn wall_turn(rig: &Rig, eye: Transform3D, gun: &Barrel, k: &Keys) -> Option<Basis> {
    let node = held::<Node3D>(&rig.me, &k._player).filter(|n| n.is_inside_tree())?;
    let mut space = node.get_world_3d()?.get_direct_space_state()?;
    #[cfg(feature = "world_hold")]
    let muzzle = {
        let fitting = turn::with(rig.a.clone(), |t| {
            t.hand()
                .and_then(|h| h.slot.get("fitting").try_to::<Gd<Object>>().ok())
        });
        if rig.aw {
            super::aw_view::hip(gun.art, fitting)?
        } else {
            super::zee::hip(gun.art, fitting)?
        }
    };
    #[cfg(not(feature = "world_hold"))]
    let muzzle = {
        let slot = turn::with(rig.a.clone(), |t| t.current());
        let fitting = rig.a.clone().call(&k.fitting_ref, &[slot.to_variant()]);
        gun.art
            .clone()
            .call(&k.hip_muzzle, &[fitting])
            .try_to::<Vector3>()
            .ok()?
    };
    let mask = held::<Object>(&rig.me, &k._fx).map_or_else(
        || read::<i64>(&rig.me, &k.wall_shot_mask),
        |fx| read::<i64>(&fx, &k.collision_mask),
    ) | read::<i64>(&rig.me, &k.wall_extra_mask);
    let mut exclude: Array<Rid> = Array::new();
    if let Ok(body) = node.try_cast::<CollisionObject3D>() {
        exclude.push(body.get_rid());
    }
    let stops = Stops {
        mask: mask as u32,
        ignore_characters: true,
        exclude,
    };
    let (row, bound) = (gun.wall, gun.bound);
    let gun = Gun {
        numbers: numbers(row),
        reach: number(row, "reach"),
        spread: number(row, "spread"),
        impulse: number(row, "impulse"),
        lean: number(row, "lean"),
        muzzle: v3(muzzle),
        scale: gun.view_scale,
        retract: 1.0,
        tilt: 1.0,
        speed: gun.speed,
        aim: gun.aim,
        strafe: (!rig.aw).then_some(gun.strafe),
    };
    let mut tools = TOOLS.with(RefCell::take).unwrap_or_else(Tools::new);
    let turn = tools.barrel(&mut space, &stops, &xf(eye), &gun, bound);
    TOOLS.with(|t| t.replace(Some(tools)));
    turn.map(|turn| gt(turn).basis)
}

/// Turns the context's direction to where a wall has pushed the barrel, from the carrier's eye, aim and speed, so a
/// server, a prediction and a replay agree. The origin stays the eye: a muzzle inside the wall would shoot through it.
fn wall_barrel(rig: &mut Rig, ctx: &mut Gd<Object>, hand: &mut Held, bound: bool, k: &Keys) {
    if held::<Node3D>(&rig.me, &k._player).is_none() || !hand.ads().is_some_and(|ads| ads.wall_shot)
    {
        return;
    }
    let Some(art) = hand.art(rig) else { return };
    let (Some(def), Some(rules)) = (&hand.def, &hand.rules) else {
        return;
    };
    let id = art.get(&k.id);
    let other = if id == def.get(&k.id) {
        None
    } else {
        ads(rules, &id, k)
    };
    let Some(row) = other
        .as_ref()
        .or(hand.ads.as_ref().and_then(Option::as_ref))
    else {
        return;
    };
    let direction = read::<Vector3>(ctx, &k.direction);
    // The other pack draws a sprinting gun without the wall push, so its shot is not turned by it either.
    let aim = if !rig.aw && read::<bool>(ctx, &k.sprinting) {
        1.0
    } else {
        read::<f64>(&rig.me, &k._ads_progress)
    };
    let strafe = entry(ctx, &k.extra, &k.strafe.to_variant())
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_else(|| read::<f64>(&rig.me, &k._drive_strafe));
    let gun = Barrel {
        art: &art,
        wall: &row.wall,
        view_scale: row.view_scale,
        speed: read::<f64>(ctx, &k.speed),
        aim,
        strafe,
        bound,
    };
    let eye = Transform3D::new(look(direction), read::<Vector3>(ctx, &k.origin));
    if let Some(turn) = wall_turn(rig, eye, &gun, k).filter(|turn| *turn != Basis::IDENTITY) {
        write(
            ctx,
            &k.direction,
            (eye.basis * (turn * Vector3::FORWARD)).normalized(),
        );
    }
}

/// Whether the aim button counts: the server does not take it on trust.
fn can_aim(
    rig: &Rig,
    command: &Gd<Object>,
    ctx: Option<&Gd<Object>>,
    hand: &mut Held,
    k: &Keys,
    keys: &RigKeys,
) -> bool {
    if read::<i64>(command, &k.buttons) & read::<i64>(&rig.me, &k.ads_button) == 0 {
        return false;
    }
    if ctx.is_some_and(|c| read::<bool>(c, &k.sprinting) && read::<bool>(c, &k.sprint_blocks_aim)) {
        return false;
    }
    hand.ads().is_some_and(|ads| ads.enabled)
        && !switching(rig, keys)
        && !read::<bool>(&rig.a, &k._reloading)
        && hand
            .art(rig)
            .is_none_or(|art| read::<bool>(&art, &k.aim_enabled))
}

/// The values the sights change on a tuning for one arsenal tick, in the order `aimed` writes them.
fn scaled(k: &Keys) -> [&StringName; 8] {
    [
        &k.spread,
        &k.spread_moving,
        &k.spread_airborne,
        &k.bloom,
        &k.recoil_pitch,
        &k.recoil_yaw,
        &k.spread_aim,
        &k.recoil_aim,
    ]
}

/// The class's `spread_aim`, `spread_hip` and `recoil_aim` for a tuning that sets none of its own.
fn preset(rig: &mut Rig, b: &Gd<Object>, def: &Gd<Object>, k: &Keys) -> Vector3 {
    let key = (
        def.instance_id().to_i64(),
        b.get(&k.accuracy_class).stringify().to_string(),
    );
    if let Some(known) = PRESET.with_borrow(|p| p.get(&key).copied()) {
        return known;
    }
    let made = if rig.aw {
        super::aw_view::class_preset(&mut rig.me, b, def)
    } else {
        super::zee::class_preset(&mut rig.me, b, def)
    };
    PRESET.with_borrow_mut(|p| {
        if p.len() >= PRESETS {
            p.clear();
        }
        p.insert(key, made);
    });
    made
}

/// The arsenal's tick with the spread and recoil scaled while the command holds the aim button. The values are put back
/// after, so the def is never left changed; the scale follows the command, so a replay agrees.
fn aimed(
    rig: &mut Rig,
    command: &Gd<Object>,
    ctx: &mut Gd<Object>,
    hand: &mut Held,
    gate: bool,
    k: &Keys,
    keys: &RigKeys,
) -> Option<Gd<Object>> {
    write(&mut rig.me, &k._ads_move, 1.0_f64);
    write(&mut rig.me, &k._ads_progress, 0.0_f64);
    let previous = held::<Object>(&rig.me, &k._previous_command);
    if !can_aim(rig, command, Some(ctx), hand, k, keys) {
        write(&mut rig.me, &k._aim_ticks, 0_i64);
        return arsenal::full(rig.a.clone(), command, ctx, previous, gate);
    }
    let def = hand.def.clone()?;
    let Some(mut b) = held::<Object>(&def, &k.tuning).filter(|t| BALLISTICS.extends(t)) else {
        return arsenal::full(rig.a.clone(), command, ctx, previous, gate);
    };
    let art = hand.art(rig);
    let ads = hand.ads()?;
    let ticks = read::<i64>(&rig.me, &k._aim_ticks) + 1;
    write(&mut rig.me, &k._aim_ticks, ticks);
    write(&mut rig.me, &k._ads_move, ads.move_speed);
    let seconds = if ads.aim_time > 0.0 {
        ads.aim_time
    } else {
        art.as_ref()
            .map_or(NO_ART_AIM_TIME, |art| read::<f64>(art, &k.aim_time))
    };
    let rate = read::<i64>(&rig.me, &k.tick_rate) as f64;
    let ramp = (ticks as f64 / (seconds * rate).max(1.0)).clamp(0.0, 1.0);
    write(&mut rig.me, &k._ads_progress, ramp);

    let names = scaled(k);
    let kept = names.map(|name| read::<f64>(&b, name));
    let spread_hip = read::<f64>(&b, &k.spread_hip);
    let class = if kept[6] >= 0.0 && spread_hip >= 0.0 && kept[7] >= 0.0 {
        Vector3::ZERO
    } else {
        preset(rig, &b, &def, k)
    };
    let own = |own: f64, class: f32| if own >= 0.0 { own } else { f64::from(class) };
    let (spread, recoil) = (lerp(1.0, ads.spread, ramp), lerp(1.0, ads.recoil, ramp));
    let factor = lerp(1.0, own(kept[6], class.x), ramp);
    // The factor scales the whole cone, so it is divided out of the hip term to leave hip * (1 - ramp).
    let hip = own(spread_hip, class.y) * (1.0 - ramp) / factor.max(0.001);
    let now = [
        kept[0] * spread + hip,
        kept[1] * spread,
        kept[2] * spread,
        kept[3] * spread,
        kept[4] * recoil,
        kept[5] * recoil,
        factor,
        lerp(1.0, own(kept[7], class.z), ramp),
    ];
    for (name, value) in names.iter().zip(now) {
        write(&mut b, name, value);
    }
    let buttons = read::<i64>(command, &k.buttons);
    let held_back = (ramp < ads.fire_min && buttons & ATTACK != 0)
        .then(|| crate::command_copy::of(command).try_to::<Gd<Object>>())
        .and_then(Result::ok)
        .map(|mut held| {
            write(&mut held, &k.buttons, buttons & !ATTACK);
            held
        });
    let out = arsenal::full(
        rig.a.clone(),
        held_back.as_ref().unwrap_or(command),
        ctx,
        previous,
        gate,
    );
    for (name, value) in names.iter().zip(kept) {
        write(&mut b, name, value);
    }
    let out = out?;
    if read::<bool>(&out, &k.used) && read::<StringName>(&out, &k.kind) == k.shot {
        let quick = ramp < 1.0 && art.is_some_and(|art| read::<bool>(&art, &k.aim_scoped));
        if let Ok(shots) = out.get(&k.shots).try_to::<AnyArray>() {
            for mut shot in shots
                .iter_shared()
                .filter_map(|s| s.try_to::<Gd<Object>>().ok())
            {
                shot.set_meta(&k.ads_progress, &ramp.to_variant());
                shot.set_meta(&k.quickscope, &quick.to_variant());
            }
        }
    }
    Some(out)
}

/// The bash on this tick, `None` when none was asked for or it may not start.
fn bash(
    rig: &mut Rig,
    command: &Gd<Object>,
    ctx: &Gd<Object>,
    tick: i64,
    k: &Keys,
    keys: &RigKeys,
) -> Option<Gd<Object>> {
    if read::<i64>(command, &k.buttons) & ALT == 0 {
        return None;
    }
    let before =
        held::<Object>(&rig.me, &k._previous_command).map_or(0, |p| read::<i64>(&p, &k.buttons));
    if before & ALT != 0
        || !read::<bool>(&rig.me, &k.allow_bash)
        || switching(rig, keys)
        || tick < read::<i64>(&rig.me, &k._bash_ready_tick)
    {
        return None;
    }
    let mut bash = held::<Object>(&rig.me, &k._bash)?;
    let def = in_hand(&rig.a)?;
    let damage = entry(&def, &k.params, &k.bash_damage.to_variant())
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0);
    if damage <= 0.0 {
        return None;
    }
    let native = BASH.extends(&bash) && BASH.own(&bash) == 0
        || ZEE_BASH.extends(&bash) && ZEE_BASH.own(&bash) == 0;
    if native {
        bash.set("def", &def.to_variant());
    } else {
        bash.call(&k.for_def, &vslice![def]);
    }
    turn::cancel_reload(&mut rig.a);
    write(&mut rig.me, &k._reload_started, -1_i64);
    let out = if native {
        super::uses::GSSimWeaponUse {}.bash(bash, ctx.clone())?
    } else {
        bash.call(&k.use_it, &vslice![ctx])
            .try_to::<Gd<Object>>()
            .ok()?
    };
    if read::<bool>(&out, &k.used) {
        let wait = turn::with(rig.a.clone(), |t| {
            t.ticks(&def, read::<i64>(&out, &k.cooldown_ticks))
        });
        write(&mut rig.me, &k._bash_ready_tick, tick + wait.max(1));
    }
    Some(out)
}

/// The bookkeeping after the arsenal's step.
fn close(rig: &mut Rig, command: &Gd<Object>, tick: i64, lane: Lane, clock: &mut Clock) {
    let def = in_hand(&rig.a);
    rig.settle(command, def.as_ref(), tick, lane);
    clock.lap(Part::Present);
    rig.keep(command, lane);
    clock.lap(Part::Copy);
}

/// A tick with no button down: no aim, bash or use, only what every tick does. A row is the arsenal's idle posture.
fn idle(
    rig: &mut Rig,
    command: &Gd<Object>,
    tick: i64,
    row: Option<(PackedFloat64Array, bool)>,
    clock: &mut Clock,
    k: &Keys,
) -> Option<Gd<Object>> {
    clock.count(false);
    rig.before(tick);
    clock.lap(Part::IdlePre);
    let out = match row {
        Some((row, still)) if ROW_HOOKS.own(&rig.a) & 1 == 0 => {
            arsenal::GSSimArsenalTurn {}.idle_tick_row(rig.a.clone(), row, still)
        }
        Some((row, still)) => rig
            .a
            .call(&k.idle_tick_row, &[row.to_variant(), still.to_variant()])
            .try_to()
            .ok(),
        None => arsenal::idle(rig.a.clone()),
    };
    clock.lap(Part::IdleArsenal);
    rig.switch_over();
    close(rig, command, tick, Lane::Idle, clock);
    out
}

/// The per-tick work of an `AwWeaponRig` or a `ZeeWeaponRig`. It holds no state, so a signal of the tick may start another.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRigTurn {}

/// Runs `act` for a rig with an arsenal.
fn on<R>(me: Gd<Object>, act: impl FnOnce(&mut Rig, &Keys, &RigKeys) -> Option<R>) -> Option<R> {
    KEYS.with(|k| rig::KEYS.with(|keys| act(&mut Rig::new(me, keys)?, k, keys)))
}

#[godot_api]
impl GSSimRigTurn {
    /// One tick of one command: the arsenal, then the bash, then the picture; the caller has checked that the rig is set
    /// up. The order is load-bearing: presentation first shows the previous tick, and a bash first can fire through a
    /// weapon being holstered. `gate` is `GSWeaponBehaviour.idle_gate != 0`, `bound` skips the wall rays in open air.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick(
        &self,
        rig: Gd<Object>,
        command: Gd<Object>,
        tick: i64,
        ctx: Option<Gd<Object>>,
        gate: bool,
        bound: bool,
        timed: bool,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimRigTurn.tick");
        on(rig, |rig, k, keys| {
            let mut clock = Clock::new(timed);
            write(&mut rig.me, &keys._last_tick, tick);
            let mut ctx = match ctx {
                Some(ctx) => ctx,
                None => {
                    let previous = rig.me.get(&k._previous_command);
                    let idle_now = idle_for::answer(&rig.a, &command, &previous, gate)
                        .unwrap_or_else(|| {
                            rig.a
                                .call(&k.is_idle_for, &[command.to_variant(), previous])
                                .booleanize()
                        });
                    if idle_now {
                        return idle(rig, &command, tick, None, &mut clock, k);
                    }
                    rig.context(tick)?
                }
            };
            write(&mut ctx, &k.tick, tick);
            write(&mut ctx, &k.authority, read::<bool>(&rig.me, &k.authority));
            super::rig_hooks::tell_sprint(&rig.me, &ctx.get(&k.sprinting));
            // The tick hands the def's aim row over; the single reads below take the rules as they stand.
            if let Some(def) = in_hand(&rig.a) {
                aim_row(&rig.me, &def, rig.aw, keys);
            }
            let mut hand = Held::new(rig, k);
            sprint_barrel(rig, &mut ctx, &mut hand, k);
            // The wall turns an aim only a use, a release or a bash reads: a trigger held inside the cadence casts no ray.
            if !(rig.aw && unread(rig, &command, &ctx, k, keys)) {
                wall_barrel(rig, &mut ctx, &mut hand, bound, k);
            }
            rig.holster(tick);
            clock.count(true);
            clock.lap(Part::Aim);

            let mut out = aimed(rig, &command, &mut ctx, &mut hand, gate, k, keys)?;
            clock.lap(Part::Arsenal);
            rig.switch_over();
            if read::<bool>(&out, &k.used) {
                rig.record(&out);
            }
            clock.lap(Part::Use);
            if let Some(hit) =
                bash(rig, &command, &ctx, tick, k, keys).filter(|hit| read::<bool>(hit, &k.used))
            {
                rig.record(&hit);
                rig.me.emit_signal(&k.bashed, &[hit.to_variant()]);
                out = hit;
            }
            clock.lap(Part::Bash);
            close(rig, &command, tick, Lane::Full, &mut clock);
            Some(out)
        })
    }

    /// The idle tick for a command the arsenal's `is_idle_for` just held for. An empty `row` steps the arsenal without
    /// its idle posture.
    #[func]
    pub(crate) fn idle_tick(
        &self,
        rig: Gd<Object>,
        command: Gd<Object>,
        tick: i64,
        row: PackedFloat64Array,
        still: bool,
        timed: bool,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimRigTurn.idle_tick");
        on(rig, |rig, k, keys| {
            write(&mut rig.me, &keys._last_tick, tick);
            let row = (!row.is_empty()).then_some((row, still));
            idle(rig, &command, tick, row, &mut Clock::new(timed), k)
        })
    }

    /// The tick of a trigger held inside the weapon's cadence: no aim, no use and no bash.
    #[func]
    pub(crate) fn cooling_tick(
        &self,
        rig: Gd<Object>,
        command: Gd<Object>,
        tick: i64,
        row: PackedFloat64Array,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimRigTurn.cooling_tick");
        on(rig, |rig, k, keys| {
            write(&mut rig.me, &keys._last_tick, tick);
            rig.before(tick);
            if let Some(def) = in_hand(&rig.a) {
                aim_row(&rig.me, &def, rig.aw, keys);
            }
            let out = if ROW_HOOKS.own(&rig.a) & 2 != 0 {
                rig.a
                    .call(&k.cooling_tick_row, &vslice![tick, row])
                    .try_to()
                    .ok()
            } else {
                arsenal::GSSimArsenalTurn {}.cooling_tick_row(
                    rig.a.clone(),
                    tick,
                    row,
                    super::lanes::gate(&rig.a),
                )
            };
            rig.switch_over();
            close(rig, &command, tick, Lane::Cooling, &mut Clock::new(false));
            out
        })
    }

    /// The tick of a carrier with nothing at all to hold, `None` (and nothing done) when there is something.
    #[func]
    pub(crate) fn empty(
        &self,
        rig: Gd<Object>,
        command: Gd<Object>,
        tick: i64,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimRigTurn.empty");
        on(rig, |rig, k, keys| {
            if read::<bool>(&rig.a, &k.disabled)
                || switching(rig, keys)
                || read::<bool>(&rig.a, &k._reloading)
                || !read::<VarDictionary>(&rig.a, &k._slots).is_empty()
            {
                return None;
            }
            write(&mut rig.me, &keys._last_tick, tick);
            rig.before(tick);
            rig.switch_over();
            close(rig, &command, tick, Lane::Full, &mut Clock::new(false));
            outcome::nothing(
                &held::<Object>(&rig.a, &k._outcome_class)?,
                "Nothing in hand.",
            )
        })
    }

    /// The rotation (view space) a wall puts on the barrel of `art` for an eye at `origin` looking along `direction`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn wall_barrel(
        &self,
        rig: Gd<Object>,
        origin: Vector3,
        direction: Vector3,
        art: Gd<Object>,
        speed: f64,
        aim: f64,
        strafe: f64,
        bound: bool,
    ) -> Basis {
        crate::calls::hit("GSSimRigTurn.wall_barrel");
        on(rig, |rig, k, _| {
            let row = ads(&held::<Object>(&rig.me, &k.ads_rules)?, &art.get(&k.id), k)?;
            let gun = Barrel {
                art: &art,
                wall: &row.wall,
                view_scale: row.view_scale,
                speed,
                aim,
                strafe,
                bound,
            };
            wall_turn(rig, Transform3D::new(look(direction), origin), &gun, k)
        })
        .unwrap_or(Basis::IDENTITY)
    }

    /// Whether the aim button of `command` counts for the weapon in hand.
    #[func]
    fn can_aim(&self, rig: Gd<Object>, command: Gd<Object>, ctx: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimRigTurn.can_aim");
        on(rig, |rig, k, keys| {
            let mut hand = Held::new(rig, k);
            Some(can_aim(rig, &command, ctx.as_ref(), &mut hand, k, keys))
        })
        .unwrap_or(false)
    }

    /// Turns the direction of `ctx` along the sprint carry's barrel.
    #[func]
    fn aim_along_sprint_barrel(&self, rig: Gd<Object>, mut ctx: Gd<Object>) {
        crate::calls::hit("GSSimRigTurn.aim_along_sprint_barrel");
        on(rig, |rig, k, _| {
            let mut hand = Held::new(rig, k);
            sprint_barrel(rig, &mut ctx, &mut hand, k);
            Some(())
        });
    }

    /// Turns the direction of `ctx` along the barrel a wall has pushed.
    #[func]
    fn aim_along_wall_barrel(&self, rig: Gd<Object>, mut ctx: Gd<Object>, bound: bool) {
        crate::calls::hit("GSSimRigTurn.aim_along_wall_barrel");
        on(rig, |rig, k, _| {
            let mut hand = Held::new(rig, k);
            wall_barrel(rig, &mut ctx, &mut hand, bound, k);
            Some(())
        });
    }

    /// The microseconds of each part and the idle and full ticks they cover since the last call; ten numbers.
    #[func]
    fn take_phases(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimRigTurn.take_phases");
        phases().into_iter().collect()
    }
}

/// Takes the part times and tick counts gathered since the last call.
pub(super) fn phases() -> Vec<i64> {
    US.iter()
        .chain(&CALLS)
        .map(|n| n.swap(0, Relaxed))
        .collect()
}
