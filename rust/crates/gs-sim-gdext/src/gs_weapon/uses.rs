//! One use of a weapon that the native world does not fire (an arsenal outside it, or a behaviour script calling its
//! base): the behaviours' `_use`, one call each. The script makes the empty objects; everything in them is set here.

use super::fired::load_round;
use crate::names::{names, read, write};
use crate::weapon::{GSSimWeaponSpread, vec3};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_weapon::bullet::length;
use gs_sim_weapon::bullet_flight;
use gs_sim_weapon::shot::{
    Recoil, RecoilState, Shot, offset_direction, recoil, scatter, seed_of_id,
};
use gs_sim_weapon::{Posture, Tuning, lerpf};

names!(Keys {
    // a behaviour
    def,
    state,
    arsenal,
    _shown,
    _pre_recoil_aim,
    _pre_recoil_crouch,
    _pre_recoil_move,
    // an arsenal and its recoil rules
    tick_rate,
    recoil_rules,
    enabled,
    reset,
    recovery,
    build,
    vertical,
    horizontal,
    punch,
    follow,
    scale,
    mult_aim,
    mult_crouch,
    mult_air,
    mult_move,
    // a definition
    id,
    tuning,
    params,
    authored_tick_rate,
    charge_ticks,
    // its ballistics
    spread_moving,
    spread_speed_ref,
    spread_airborne,
    spread_crouched,
    min_charge_damage,
    speed,
    min_speed,
    recoil_pitch,
    recoil_yaw,
    recoil_recovery,
    recoil_build,
    recoil_build_max,
    recoil_camera,
    recoil_seed,
    recoil_aim,
    recoil_crouch,
    recoil_braced,
    recoil_move,
    // its loose parameters
    ramp_ticks,
    ramp_from,
    reach,
    arc_degrees,
    rays,
    projectile_id,
    speed_scales_with_cook,
    // a context
    entity,
    tick,
    index,
    origin,
    direction,
    charge,
    held_ticks,
    airborne,
    crouched,
    sliding,
    sprinting,
    wall_running,
    hurt_tick,
    aiming,
    replayed,
    // a shot and a spawn
    weapon_id,
    attacker,
    damage,
    damage_type,
    max_range,
    spread,
    pellets,
    pellet_count,
    fixed_pattern,
    splash_radius,
    splash_damage,
    splash_type,
    splash_hurts_owner,
    velocity,
    owner_entity,
    gravity_scale,
    radius,
    life_ticks,
    fuse_ticks,
    meta,
    // an outcome
    shots,
    spawns,
    events,
    recoil,
    recoil_signed,
    // the burst a weapon keeps in its state
    recoil_n,
    recoil_tick,
    recoil_ax,
    recoil_ay,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

type Obj = Gd<Object>;

/// The object in a property; `None` for nil and for a freed one.
fn object(of: &Obj, key: &StringName) -> Option<Obj> {
    of.get(key).try_to::<Option<Obj>>().ok().flatten()
}

fn num(of: &Obj, key: &StringName) -> f64 {
    read(of, key)
}

fn number(v: &Variant) -> Option<f64> {
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
}

/// A field that is unset below 0.
fn or_else(value: f64, fallback: f64) -> f64 {
    if value >= 0.0 { value } else { fallback }
}

/// A behaviour, its definition and its ballistics, as `GSWeaponBehaviour`'s helpers read them.
struct Weapon<'a> {
    behaviour: Obj,
    arsenal: Option<Obj>,
    def: Obj,
    id: StringName,
    b: Option<Obj>,
    k: &'a Keys,
}

impl<'a> Weapon<'a> {
    fn new(behaviour: Obj, b: Option<Obj>, k: &'a Keys) -> Option<Self> {
        let def = object(&behaviour, &k.def)?;
        Some(Self {
            arsenal: object(&behaviour, &k.arsenal),
            id: read(&def, &k.id),
            behaviour,
            def,
            b,
            k,
        })
    }

    /// `GSWeaponBehaviour.tune`: the tuning's own property, else the loose parameter.
    fn tune(&self, key: &StringName) -> Option<Variant> {
        if let Some(own) = object(&self.def, &self.k.tuning) {
            let v = own.get(key);
            if !v.is_nil() {
                return Some(v);
            }
        }
        let params = self
            .def
            .get(&self.k.params)
            .try_to::<AnyDictionary>()
            .ok()?;
        params.get(&key.to_variant())
    }

    fn tune_float(&self, key: &StringName, fallback: f64) -> f64 {
        self.tune(key).as_ref().and_then(number).unwrap_or(fallback)
    }

    fn tune_int(&self, key: &StringName, fallback: i64) -> i64 {
        self.tune(key)
            .as_ref()
            .and_then(number)
            .map_or(fallback, |n| n as i64)
    }

    /// A number of the ballistics, else the loose parameter of the same name.
    fn own(&self, key: &StringName, fallback: f64) -> f64 {
        match &self.b {
            Some(b) => num(b, key),
            None => self.tune_float(key, fallback),
        }
    }

    fn rate(&self) -> i64 {
        self.arsenal
            .as_ref()
            .map_or(0, |a| read(a, &self.k.tick_rate))
    }

    fn scaled_ticks(&self, ticks: i64) -> i64 {
        let authored: i64 = read(&self.def, &self.k.authored_tick_rate);
        let rate = self.rate();
        if ticks <= 0 || authored <= 0 || rate <= 0 || rate == authored {
            return ticks;
        }
        ((ticks as f64 * rate as f64 / authored as f64).round() as i64).max(1)
    }

    fn damage_at(&self, charge: f64, fallback: f64) -> f64 {
        let k = self.k;
        match &self.b {
            Some(b) => {
                num(b, &k.damage) * lerpf(num(b, &k.min_charge_damage), 1.0, charge.clamp(0.0, 1.0))
            }
            None => self.tune_float(&k.damage, fallback),
        }
    }

    fn speed_at(&self, charge: f64, fallback: f64) -> f64 {
        let k = self.k;
        match &self.b {
            Some(b) => lerpf(
                num(b, &k.min_speed),
                num(b, &k.speed),
                charge.clamp(0.0, 1.0),
            ),
            None => self.tune_float(&k.speed, fallback),
        }
    }

    /// What a use launches: `projectile_id`, else the weapon's own id.
    fn projectile(&self) -> StringName {
        self.tune(&self.k.projectile_id)
            .map_or_else(|| self.id.clone(), |v| StringName::from(&v.stringify()))
    }

    /// The arsenal's recoil rules while they are on.
    fn rules(&self) -> Option<Obj> {
        self.any_rules().filter(|r| read(r, &self.k.enabled))
    }

    fn any_rules(&self) -> Option<Obj> {
        object(self.arsenal.as_ref()?, &self.k.recoil_rules)
    }

    /// The weapon's recoil multipliers for aiming, crouching and moving, after the class presets a hitscan holds.
    fn own_posture(&self, b: &Obj) -> [f64; 3] {
        let (h, k) = (&self.behaviour, self.k);
        [
            or_else(num(b, &k.recoil_aim), num(h, &k._pre_recoil_aim)),
            or_else(num(b, &k.recoil_crouch), num(h, &k._pre_recoil_crouch))
                * num(b, &k.recoil_braced),
            or_else(num(b, &k.recoil_move), num(h, &k._pre_recoil_move)),
        ]
    }

    /// `Recoil::from_row`'s row: the rules' numbers times the weapon's.
    fn recoil_row(&self, b: &Obj, r: &Obj, own: [f64; 3]) -> [f64; 18] {
        recoil_row(self.k, b, r, own, &self.id, self.rate())
    }

    fn flat_recoil(&self, b: &Obj, scale: f64) -> Vector2 {
        let k = self.k;
        Vector2::new(num(b, &k.recoil_pitch) as f32, num(b, &k.recoil_yaw) as f32) * scale as f32
    }
}

fn recoil_row(k: &Keys, b: &Obj, r: &Obj, own: [f64; 3], id: &StringName, rate: i64) -> [f64; 18] {
    let seed = match read::<i64>(b, &k.recoil_seed) {
        0 => seed_of_id(id.to_string().as_bytes()),
        set => set,
    };
    let build = num(r, &k.build);
    [
        rate as f64,
        num(r, &k.reset),
        num(b, &k.recoil_recovery) * num(r, &k.recovery),
        num(b, &k.recoil_build) * build,
        num(b, &k.recoil_build_max) * build,
        num(b, &k.recoil_pitch) * num(r, &k.vertical),
        num(b, &k.recoil_yaw) * num(r, &k.horizontal),
        or_else(num(b, &k.recoil_camera), num(r, &k.punch)),
        num(r, &k.follow),
        seed as f64,
        num(r, &k.scale),
        num(r, &k.mult_aim),
        num(r, &k.mult_crouch),
        num(r, &k.mult_air),
        num(r, &k.mult_move),
        own[0],
        own[1],
        own[2],
    ]
}

pub(super) fn definition_rows(
    defs: &Obj,
    def: &Obj,
    arsenal: &Obj,
    b: &Obj,
) -> (PackedFloat64Array, PackedFloat64Array) {
    KEYS.with(|k| {
        let mut h = defs
            .get("_hitscan_type")
            .to::<Obj>()
            .call("new", &[])
            .to::<Obj>();
        h.set("def", &def.to_variant());
        h.set("arsenal", &arsenal.to_variant());
        let w = Weapon {
            behaviour: h.clone(),
            arsenal: Some(arsenal.clone()),
            def: def.clone(),
            id: def.get("id").to(),
            b: Some(b.clone()),
            k,
        };
        let tuning = super::spread::definition_row(&mut h, def, b);
        let rules = w
            .any_rules()
            .unwrap_or_else(|| defs.get("_recoil_type").to::<Obj>().call("new", &[]).to());
        let enabled = rules.get("enabled").booleanize();
        let factor = |key: &str| {
            if enabled {
                rules.get(key).to::<f64>()
            } else {
                1.0
            }
        };
        let mut row = Vec::with_capacity(23);
        row.extend([
            f64::from(enabled),
            num(b, &k.recoil_pitch),
            num(b, &k.recoil_yaw),
            factor("vertical"),
            factor("horizontal"),
        ]);
        row.extend(w.recoil_row(b, &rules, w.own_posture(b)));
        (tuning, PackedFloat64Array::from(row.as_slice()))
    })
}

pub(crate) fn strike(behaviour: &mut Obj) -> Variant {
    let mut strike = behaviour.get("strike_type");
    if strike.is_nil() {
        let mut class = behaviour.get("_damage_type").to::<Obj>();
        let stock = class
            .clone()
            .try_cast::<godot::classes::Script>()
            .is_ok_and(|script| {
                matches!(
                    script.get_path().to_string().as_str(),
                    "res://addons/fc_weapons/content/aw_weapon_damage.gd"
                        | "res://addons/zee_weapons/content/zee_weapon_damage.gd"
                )
            });
        if stock
            && let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(
                "res://addons/gs_combat/core/gs_damage_type.gd",
            )
            && let Ok(mut kind) = script.call("new", &[]).try_to::<Obj>()
        {
            kind.set("id", &StringName::from("strike").to_variant());
            kind.set("display_name", &GString::from("Strike").to_variant());
            kind.set("armour_share", &0.15.to_variant());
            kind.set("armour_wear", &0.5.to_variant());
            kind.set("self_scale", &0.0.to_variant());
            strike = kind.to_variant();
        } else {
            strike = class.call("strike", &[]);
        }
        behaviour.set("strike_type", &strike);
    }
    strike
}

/// A use's context.
struct Use {
    entity: i64,
    index: i64,
    origin: Vector3,
    direction: Vector3,
    charge: f64,
    held_ticks: i64,
    replayed: bool,
    posture: Posture,
}

impl Use {
    fn new(ctx: &Obj, k: &Keys) -> Self {
        Self {
            entity: read(ctx, &k.entity),
            index: read(ctx, &k.index),
            origin: read(ctx, &k.origin),
            direction: read(ctx, &k.direction),
            charge: read(ctx, &k.charge),
            held_ticks: read(ctx, &k.held_ticks),
            replayed: read(ctx, &k.replayed),
            posture: Posture {
                speed: read(ctx, &k.speed),
                airborne: read(ctx, &k.airborne),
                crouched: read(ctx, &k.crouched),
                aiming: read(ctx, &k.aiming),
                sliding: read(ctx, &k.sliding),
                sprinting: read(ctx, &k.sprinting),
                wall_running: read(ctx, &k.wall_running),
                tick: read(ctx, &k.tick),
                hurt_tick: read(ctx, &k.hurt_tick),
            },
        }
    }

    /// `Posture::from_row`'s row.
    fn posture_row(&self) -> PackedFloat64Array {
        let p = &self.posture;
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        PackedFloat64Array::from([
            p.speed,
            flag(p.airborne),
            flag(p.crouched),
            flag(p.aiming),
            flag(p.sliding),
            flag(p.sprinting),
            flag(p.wall_running),
            p.tick as f64,
            p.hurt_tick as f64,
        ])
    }

    /// The fields every ray has.
    #[allow(clippy::too_many_arguments)]
    fn aim(
        &self,
        shot: &mut Obj,
        w: &Weapon,
        damage: f64,
        reach: f64,
        pellets: i64,
        spread: f64,
        fixed: bool,
    ) {
        let k = w.k;
        write(shot, &k.weapon_id, w.id.clone());
        write(shot, &k.attacker, self.entity);
        write(shot, &k.tick, self.posture.tick);
        write(shot, &k.index, self.index);
        write(shot, &k.origin, self.origin);
        write(shot, &k.direction, self.direction);
        write(shot, &k.damage, damage);
        write(shot, &k.max_range, reach);
        write(shot, &k.replayed, self.replayed);
        write(shot, &k.pellet_count, pellets);
        write(shot, &k.spread, spread);
        write(shot, &k.fixed_pattern, fixed);
        if let Some(b) = &w.b {
            shot.set(&k.damage_type, &b.get(&k.damage_type));
        }
    }

    /// `GSShot.scatter`.
    fn scatter(&self, shot: &Obj, pellets: i64, spread: f64, fixed: bool, k: &Keys) {
        let Ok(mut into) = shot.get(&k.pellets).try_to::<Array<Vector3>>() else {
            return;
        };
        let mut rays = Vec::new();
        scatter(
            &Shot {
                direction: vec3(self.direction),
                spread,
                entity: self.entity,
                tick: self.posture.tick,
                index: self.index,
                pellet_count: pellets,
                fixed,
            },
            &mut rays,
        );
        into.clear();
        for v in &rays {
            into.push(Vector3::new(v.x, v.y, v.z));
        }
    }

    /// The fields everything launched has.
    fn launch(&self, spawn: &mut Obj, w: &Weapon, velocity: Vector3, damage: f64) {
        let k = w.k;
        write(spawn, &k.id, w.projectile());
        write(spawn, &k.origin, self.origin);
        write(spawn, &k.velocity, velocity);
        write(spawn, &k.owner_entity, self.entity);
        write(spawn, &k.tick, self.posture.tick);
        write(spawn, &k.damage, damage);
        if let Some(b) = &w.b {
            for key in [
                &k.damage_type,
                &k.radius,
                &k.splash_radius,
                &k.splash_damage,
            ] {
                spawn.set(key, &b.get(key));
            }
        }
    }
}

fn push(of: &Obj, list: &StringName, value: &Variant, _k: &Keys) {
    of.get(list).call("append", std::slice::from_ref(value));
}

fn note(spawn: &Obj, key: &str, value: Variant, k: &Keys) {
    spawn.get(&k.meta).to::<VarDictionary>().set(key, value);
}

/// `GSWeaponRecoilRules.apply` for a launched round: advances the burst in `state`, sets the view kick on `out` and
/// answers where the round leaves.
fn kicked(w: &Weapon, u: &Use, out: &mut Obj, b: &Obj, rules: &Obj) -> Vector3 {
    let k = w.k;
    let Some(r) = Recoil::from_row(&w.recoil_row(b, rules, [1.0; 3])) else {
        return u.direction;
    };
    let Ok(state) = super::loan::state(&w.behaviour).try_to::<AnyDictionary>() else {
        return u.direction;
    };
    let kick = apply_recoil(k, &r, &u.posture, state, out);
    let v = offset_direction(vec3(u.direction), kick.offset.0, kick.offset.1);
    Vector3::new(v.x, v.y, v.z)
}

fn apply_recoil(
    k: &Keys,
    r: &Recoil,
    posture: &Posture,
    state: AnyDictionary,
    out: &mut Obj,
) -> gs_sim_weapon::shot::Kick {
    let kick = crate::any_dict::edit(state, |state| {
        let mut s = RecoilState {
            n: state
                .get(&k.recoil_n)
                .as_ref()
                .and_then(number)
                .map(|n| n as i64),
            tick: state
                .get(&k.recoil_tick)
                .as_ref()
                .and_then(number)
                .map(|n| n as i64),
            ax: state.get(&k.recoil_ax).as_ref().and_then(number),
            ay: state.get(&k.recoil_ay).as_ref().and_then(number),
        };
        let kick = recoil(r, posture, &mut s);
        state.set(&k.recoil_n, s.n.unwrap_or(0));
        state.set(&k.recoil_tick, s.tick.unwrap_or(0));
        state.set(&k.recoil_ax, s.ax.unwrap_or(0.0));
        state.set(&k.recoil_ay, s.ay.unwrap_or(0.0));
        kick
    });
    write(out, &k.recoil, Vector2::new(kick.view.0, kick.view.1));
    write(out, &k.recoil_recovery, r.recovery);
    write(out, &k.recoil_signed, true);
    kick
}
pub(crate) fn replay_recoil(
    rules: &Obj,
    tuning: &Obj,
    state: AnyDictionary,
    posture: Posture,
    id: &StringName,
    rate: i64,
    out: &mut Obj,
) {
    KEYS.with(|k| {
        let row = recoil_row(k, tuning, rules, [1.0; 3], id, rate);
        if let Some(r) = Recoil::from_row(&row) {
            apply_recoil(k, &r, &posture, state, out);
        }
    });
}

/// The behaviours' `_use`. `b` is the definition's `GSWeaponBallistics`, or null for one tuned by loose parameters.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponUse {}

#[godot_api]
impl GSSimWeaponUse {
    /// `GSWeaponBeam._use`: one ray, its damage ramping up with the ticks the button has been down.
    #[func]
    pub(super) fn beam(&self, behaviour: Obj, ctx: Obj, out: Obj, mut shot: Obj, b: Option<Obj>) {
        crate::calls::hit("GSSimWeaponUse.beam");
        KEYS.with(|k| {
            let Some(w) = Weapon::new(behaviour, b, k) else {
                return;
            };
            let u = Use::new(&ctx, k);
            let mut damage = w.own(&k.damage, 8.0);
            let ramp = w.scaled_ticks(w.tune_int(&k.ramp_ticks, 0));
            if ramp > 0 {
                let t = (u.held_ticks as f64 / ramp as f64).clamp(0.0, 1.0);
                damage *= lerpf(w.tune_float(&k.ramp_from, 0.4), 1.0, t);
            }
            let spread = w.b.as_ref().map_or(0.0, |b| {
                Tuning {
                    spread: num(b, &k.spread),
                    spread_moving: num(b, &k.spread_moving),
                    spread_speed_ref: num(b, &k.spread_speed_ref),
                    spread_airborne: num(b, &k.spread_airborne),
                    spread_crouched: num(b, &k.spread_crouched),
                    ..Tuning::default()
                }
                .spread_for(
                    u.posture.speed,
                    u.posture.airborne,
                    u.posture.crouched,
                )
            });
            u.aim(
                &mut shot,
                &w,
                damage,
                w.own(&k.max_range, 20.0),
                1,
                spread,
                false,
            );
            u.scatter(&shot, 1, spread, false, k);
            push(&out, &k.shots, &shot.to_variant(), k);
        });
    }

    #[func]
    fn accuracy_class(
        explicit: GString,
        tags: godot::builtin::AnyArray,
        id: StringName,
    ) -> GString {
        super::spread::accuracy_class(&explicit, &tags.to_variant(), &id)
    }

    #[func]
    fn accuracy_preset(class: GString, key: GString) -> f64 {
        super::spread::accuracy_preset(&class, &key)
    }

    /// AwWeaponBash: a fixed three-ray shove with its own cadence.
    #[func]
    pub(super) fn bash(&self, mut behaviour: Obj, ctx: Obj) -> Option<Obj> {
        KEYS.with(|k| {
            let w = Weapon::new(behaviour.clone(), None, k)?;
            let params = w.def.get("params").to::<VarDictionary>();
            let param = |key: &str, fallback: f64| {
                params
                    .get(key)
                    .as_ref()
                    .and_then(number)
                    .unwrap_or(fallback)
            };
            let mut out = super::outcome::nothing(&behaviour.get("_outcome_type").to(), "")?;
            out.set("kind", &StringName::from("swing").to_variant());
            out.set("used", &true.to_variant());
            let mut shot = behaviour
                .get("_payload_type")
                .to::<Obj>()
                .call("new", &[])
                .to::<Obj>();
            let u = Use::new(&ctx, k);
            u.aim(
                &mut shot,
                &w,
                param("bash_damage", 40.0),
                param("bash_reach", 1.9),
                3,
                11.0,
                true,
            );
            let strike = strike(&mut behaviour);
            if !strike.is_nil() {
                shot.set("damage_type", &strike)
            }
            u.scatter(&shot, 3, 11.0, true, k);
            push(&out, &k.shots, &shot.to_variant(), k);
            out.set(
                "cooldown_ticks",
                &(param("bash_cooldown_ticks", 51.0) as i64)
                    .max(1)
                    .to_variant(),
            );
            out.set("ammo_used", &0i64.to_variant());
            out.set("recoil", &Vector2::new(0.8, 0.0).to_variant());
            let mut event = VarDictionary::new();
            event.set("event", "bash");
            event.set("weapon", GString::from(&w.id));
            out.get("events").to::<Array<VarDictionary>>().push(&event);
            Some(out)
        })
    }

    /// `GSWeaponMelee._use`: a fan of rays, the same one every swing.
    #[func]
    pub(super) fn melee(&self, behaviour: Obj, ctx: Obj, out: Obj, mut shot: Obj, b: Option<Obj>) {
        crate::calls::hit("GSSimWeaponUse.melee");
        KEYS.with(|k| {
            let Some(w) = Weapon::new(behaviour, b, k) else {
                return;
            };
            let u = Use::new(&ctx, k);
            let reach = match &w.b {
                Some(b) => num(b, &k.max_range),
                None => w.tune_float(&k.reach, 2.0),
            };
            let rays = w.tune_int(&k.rays, 3).max(1);
            let spread = w.tune_float(&k.arc_degrees, 30.0) * 0.5;
            u.aim(
                &mut shot,
                &w,
                w.damage_at(u.charge, 50.0),
                reach,
                rays,
                spread,
                true,
            );
            u.scatter(&shot, rays, spread, true, k);
            push(&out, &k.shots, &shot.to_variant(), k);
        });
    }

    /// `GSWeaponProjectile._use`: something launched, along the kicked view when the arsenal has recoil rules.
    #[func]
    pub(super) fn projectile(
        &self,
        behaviour: Obj,
        ctx: Obj,
        mut out: Obj,
        mut spawn: Obj,
        b: Option<Obj>,
    ) {
        crate::calls::hit("GSSimWeaponUse.projectile");
        KEYS.with(|k| {
            let Some(w) = Weapon::new(behaviour, b, k) else {
                return;
            };
            let u = Use::new(&ctx, k);
            let mut direction = u.direction;
            if let Some(b) = &w.b {
                match w.rules() {
                    Some(rules) => direction = kicked(&w, &u, &mut out, b, &rules),
                    None => write(&mut out, &k.recoil, w.flat_recoil(b, 1.0)),
                }
                write(&mut spawn, &k.gravity_scale, num(b, &k.gravity_scale));
                write(
                    &mut spawn,
                    &k.life_ticks,
                    w.scaled_ticks(read(b, &k.life_ticks)),
                );
            }
            let velocity = direction * w.speed_at(u.charge, 60.0) as f32;
            u.launch(&mut spawn, &w, velocity, w.damage_at(u.charge, 50.0));
            note(&spawn, "charge", u.charge.to_variant(), k);
            push(&out, &k.spawns, &spawn.to_variant(), k);
        });
    }

    /// `GSWeaponThrown._use`: a throw with what the cook left of its fuse. Both are in running ticks. A cooked throw
    /// is not a harder one unless `speed_scales_with_cook`; one cooked to the end goes off in the hand.
    #[func]
    pub(super) fn thrown(
        &self,
        behaviour: Obj,
        ctx: Obj,
        out: Obj,
        mut spawn: Obj,
        b: Option<Obj>,
    ) {
        crate::calls::hit("GSSimWeaponUse.thrown");
        KEYS.with(|k| {
            let Some(w) = Weapon::new(behaviour, b, k) else {
                return;
            };
            let u = Use::new(&ctx, k);
            let fuse = w.scaled_ticks(w.tune_int(&k.fuse_ticks, 256));
            let cook = w.scaled_ticks(read(&w.def, &k.charge_ticks));
            let cooked = (u.charge * cook as f64).round() as i64;
            let left = (fuse - cooked).max(0);
            let scales = w
                .tune(&k.speed_scales_with_cook)
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(false);
            let speed = match &w.b {
                Some(b) if !scales => num(b, &k.speed),
                _ => w.speed_at(u.charge, 18.0),
            };
            let velocity = if left > 0 {
                u.direction * speed as f32
            } else {
                Vector3::ZERO
            };
            u.launch(&mut spawn, &w, velocity, w.own(&k.damage, 0.0));
            write(&mut spawn, &k.fuse_ticks, left);
            if let Some(b) = &w.b {
                write(
                    &mut spawn,
                    &k.gravity_scale,
                    num(b, &k.gravity_scale).max(1.0),
                );
                write(
                    &mut spawn,
                    &k.life_ticks,
                    w.scaled_ticks(read(b, &k.life_ticks)).max(left + 1),
                );
            }
            if left <= 0 {
                let mut e = VarDictionary::new();
                e.set(&"event".to_variant(), &"cooked_off".to_variant());
                e.set(&"weapon".to_variant(), &w.id.to_string().to_variant());
                push(&out, &k.events, &e.to_variant(), k);
            }
            note(&spawn, "cooked_ticks", cooked.to_variant(), k);
            push(&out, &k.spawns, &spawn.to_variant(), k);
        });
    }

    /// `GSWeaponHitscan._use` whole: the behaviour's twin brought up to date for [param b], then [method hitscan].
    #[func]
    pub(super) fn hitscan_use(
        &self,
        behaviour: Obj,
        ctx: Obj,
        out: Obj,
        shot: Obj,
        b: Option<Obj>,
    ) {
        crate::calls::hit("GSSimWeaponUse.hitscan_use");
        let cones = b
            .as_ref()
            .and_then(|b| super::spread::cones_for(behaviour.clone(), b));
        self.hitscan(behaviour, ctx, out, shot, b, cones);
    }

    /// `GSWeaponHitscan._tick`: rows up to date, one tick with the posture read from [param ctx] (null: none).
    #[func]
    fn advance_hitscan(&self, behaviour: Obj, ballistics: Obj, ctx: Option<Obj>) {
        crate::calls::hit("GSSimWeaponUse.advance_hitscan");
        super::spread::advance_hitscan(behaviour, ballistics, ctx);
    }

    /// Whether the behaviour's twin holds its rows for [param ballistics], bringing them up to date first.
    #[func]
    fn ready_hitscan(&self, behaviour: Obj, ballistics: Obj) -> bool {
        crate::calls::hit("GSSimWeaponUse.ready_hitscan");
        super::spread::cones_for(behaviour, &ballistics).is_some()
    }

    /// `GSWeaponHitscan._refresh_shown`: the cone for [param posture] over today's state, else [param shown].
    #[func]
    fn shown_hitscan(
        &self,
        behaviour: Obj,
        ballistics: Obj,
        posture: PackedFloat64Array,
        shown: f64,
    ) -> f64 {
        crate::calls::hit("GSSimWeaponUse.shown_hitscan");
        let Some(twin) = super::spread::cones_for(behaviour.clone(), &ballistics) else {
            return shown;
        };
        match super::loan::state(&behaviour).try_to::<AnyDictionary>() {
            Ok(state) => twin.bind().spread(state, posture),
            Err(_) => shown,
        }
    }

    /// `GSWeaponHitscan._class_of`.
    #[func]
    fn class_of(&self, behaviour: Obj, ballistics: Option<Obj>) -> GString {
        crate::calls::hit("GSSimWeaponUse.class_of");
        super::spread::class_of(behaviour, ballistics)
    }

    /// `GSWeaponTrajectory.drop_at`: vertical drop in metres, drift right, flight time and speed left at
    /// [param range_m] for a bullet fired level through [param air].
    #[func]
    fn drop_at(&self, ballistics: Obj, range_m: f64, air: Vector3) -> VarDictionary {
        crate::calls::hit("GSSimWeaponUse.drop_at");
        let number = |name: &str| ballistics.get(name).try_to::<f64>().unwrap_or(0.0);
        let tuning = bullet_flight::Tuning {
            gravity: number("bullet_gravity"),
            drag: number("drag"),
            max_range: 0.0,
        };
        let dt = 1.0 / 120.0;
        let air = [air.x, air.y, air.z];
        let mut position = [0.0f32; 3];
        let mut velocity = [0.0, 0.0, -number("muzzle_velocity") as f32];
        let mut time = 0.0;
        while f64::from(-position[2]) < range_m && time < 30.0 && length(velocity) > 1.0 {
            (position, velocity) = bullet_flight::step(position, velocity, &tuning, air, dt);
            time += dt;
        }
        let mut out = VarDictionary::new();
        out.set("drop", -position[1]);
        out.set("drift", position[0]);
        out.set("time", time);
        out.set("speed", length(velocity));
        out
    }

    /// `GSWeaponHitscan._use`: the cone, the kick, the pellets and the loaded round. `cones` is the behaviour's
    /// `GSSimWeaponSpread`, or null while its rows are not up to date: then the authored cone alone is left. The
    /// behaviour's class presets are those of `b`.
    #[func]
    fn hitscan(
        &self,
        behaviour: Obj,
        ctx: Obj,
        mut out: Obj,
        mut shot: Obj,
        b: Option<Obj>,
        cones: Option<Gd<GSSimWeaponSpread>>,
    ) {
        crate::calls::hit("GSSimWeaponUse.hitscan");
        KEYS.with(|k| {
            let Some(mut w) = Weapon::new(behaviour, b, k) else {
                return;
            };
            let u = Use::new(&ctx, k);
            let spread = w.own(&k.spread, 0.0);
            let (pellets, fixed) = match &w.b {
                Some(b) => (read(b, &k.pellets), read(b, &k.fixed_pattern)),
                None => (w.tune_int(&k.pellets, 1), false),
            };
            let damage = w.damage_at(u.charge, 20.0);
            u.aim(
                &mut shot,
                &w,
                damage,
                w.own(&k.max_range, 200.0),
                pellets,
                spread,
                fixed,
            );
            let rules = w.rules();
            let mut fired = false;
            if let Some(b) = w.b.clone() {
                for key in [
                    &k.splash_radius,
                    &k.splash_damage,
                    &k.splash_type,
                    &k.splash_hurts_owner,
                ] {
                    shot.set(key, &b.get(key));
                }
                let own = w.own_posture(&b);
                if let Some(cones) = cones {
                    fired = whole(
                        &mut w,
                        &u,
                        &mut out,
                        &mut shot,
                        &b,
                        rules.as_ref(),
                        own,
                        cones,
                        (pellets, fixed),
                    );
                }
                if rules.is_none() {
                    let p = &u.posture;
                    let mut scale = w.any_rules().map_or(1.0, |r| num(&r, &k.scale));
                    for (on, factor) in [p.aiming, p.crouched, p.airborne || p.speed >= 0.5]
                        .into_iter()
                        .zip(own)
                    {
                        if on {
                            scale *= factor;
                        }
                    }
                    write(&mut out, &k.recoil, w.flat_recoil(&b, scale));
                }
            }
            if !fired {
                u.scatter(&shot, pellets, spread, fixed, k);
            }
            if let Some(arsenal) = &w.arsenal {
                load_round(&mut shot, arsenal, &w.id, w.b.as_ref());
            }
            push(&out, &k.shots, &shot.to_variant(), k);
        });
    }
}

/// The use's cone, kick, pellets and bloom by `GSSimWeaponSpread.fire`. False when refused, with nothing written.
#[expect(clippy::too_many_arguments, reason = "one use and what it fires")]
fn whole(
    w: &mut Weapon,
    u: &Use,
    out: &mut Obj,
    shot: &mut Obj,
    b: &Obj,
    rules: Option<&Obj>,
    own: [f64; 3],
    mut cones: Gd<GSSimWeaponSpread>,
    (pellets, fixed): (i64, bool),
) -> bool {
    let k = w.k;
    let row = rules.map(|r| w.recoil_row(b, r, own));
    let Ok(state) = super::loan::state(&w.behaviour).try_to::<AnyDictionary>() else {
        return false;
    };
    let Ok(rays) = shot.get(&k.pellets).try_to::<Array<Vector3>>() else {
        return false;
    };
    let fired = cones.bind_mut().fire(
        state,
        u.posture_row(),
        row.map_or_else(PackedFloat64Array::new, PackedFloat64Array::from),
        u.direction,
        u.entity,
        u.index,
        pellets,
        fixed,
        rays,
    );
    let &[spread, shown, pitch, yaw, x, y, z] = fired.as_slice() else {
        return false;
    };
    write(shot, &k.spread, spread);
    write(&mut w.behaviour, &k._shown, shown);
    if let Some(row) = row {
        write(out, &k.recoil, Vector2::new(pitch as f32, yaw as f32));
        write(out, &k.recoil_recovery, row[2]);
        write(out, &k.recoil_signed, true);
        write(
            shot,
            &k.direction,
            Vector3::new(x as f32, y as f32, z as f32),
        );
    }
    true
}
