//! Reads the rules and definitions of [`crate::world::GSSimWorld`] out of the dictionaries a game sends once.
//!
//! A field that is missing, mistyped or unknown is an error with its name, never a silent default: a renamed key would
//! otherwise be a weapon that behaves differently in the native tick only.

use godot::prelude::*;
use gs_sim_arsenal::{
    Action, Ballistics, Bash, Carry, Def, Mode, RecoilRow, Rules as ArsenalRules,
};
use gs_sim_damage::{DamageType, Rules as DamageRules, Vitals};
use gs_sim_math::Vec3;
use gs_sim_weapon::{Tuning, shot::Recoil};
use gs_sim_world::{Ads, Handling, Rules, WallGun};

/// One dictionary being read.
pub(crate) struct Read<'a> {
    from: &'a VarDictionary,
    seen: Vec<&'static str>,
    wrong: Vec<String>,
}

fn number(v: &Variant) -> Option<f64> {
    match v.get_type() {
        VariantType::FLOAT => v.try_to::<f64>().ok(),
        VariantType::INT => v.try_to::<i64>().ok().map(|i| i as f64),
        VariantType::BOOL => v.try_to::<bool>().ok().map(f64::from),
        _ => None,
    }
}

impl<'a> Read<'a> {
    pub(crate) fn new(from: &'a VarDictionary) -> Self {
        Self {
            from,
            seen: Vec::new(),
            wrong: Vec::new(),
        }
    }

    fn at(&mut self, key: &'static str) -> Option<Variant> {
        self.seen.push(key);
        self.from.get(key).filter(|v| !v.is_nil())
    }

    /// The field, or `or` when it is not there.
    pub(crate) fn num_or(&mut self, key: &'static str, or: f64) -> f64 {
        let Some(v) = self.at(key) else {
            return or;
        };
        number(&v).unwrap_or_else(|| {
            self.wrong.push(format!("{key} is not a number"));
            or
        })
    }

    pub(crate) fn num(&mut self, key: &'static str) -> f64 {
        if self.from.get(key).is_none() {
            self.wrong.push(format!("{key} is missing"));
        }
        self.num_or(key, 0.0)
    }

    pub(crate) fn int_or(&mut self, key: &'static str, or: i64) -> i64 {
        match self.at(key) {
            None => or,
            Some(v) if v.get_type() == VariantType::INT => v.try_to_relaxed::<i64>().unwrap_or(or),
            Some(v) => number(&v).map(|n| n as i64).unwrap_or_else(|| {
                self.wrong.push(format!("{key} is not a whole number"));
                or
            }),
        }
    }

    pub(crate) fn int(&mut self, key: &'static str) -> i64 {
        if self.from.get(key).is_none() {
            self.wrong.push(format!("{key} is missing"));
        }
        self.int_or(key, 0)
    }

    pub(crate) fn flag_or(&mut self, key: &'static str, or: bool) -> bool {
        self.num_or(key, f64::from(or)) != 0.0
    }

    pub(crate) fn flag(&mut self, key: &'static str) -> bool {
        self.num(key) != 0.0
    }

    /// A typed field, `None` when it is not there.
    pub(crate) fn maybe<T: FromGodot>(&mut self, key: &'static str) -> Option<T> {
        let v = self.at(key)?;
        let got = v.try_to_relaxed::<T>().ok();
        if got.is_none() {
            self.wrong
                .push(format!("{key} has type {:?}", v.get_type()));
        }
        got
    }

    /// Whether all of it was understood; says what was not.
    pub(crate) fn done(mut self, what: &str) -> bool {
        for key in self.from.keys_array().iter_shared() {
            let key = key.to_string();
            if !self.seen.iter().any(|s| *s == key) {
                self.wrong.push(format!("{key} is unknown"));
            }
        }
        if !self.wrong.is_empty() {
            godot_error!("GSSimWorld: {what}: {}", self.wrong.join(", "));
        }
        self.wrong.is_empty()
    }
}

fn row(r: &mut Read, key: &'static str) -> Option<PackedFloat64Array> {
    r.maybe::<PackedFloat64Array>(key)
}

fn ballistics(r: &mut Read) -> Ballistics {
    Ballistics {
        damage: r.num("damage"),
        min_charge_damage: r.num("min_charge_damage"),
        damage_type: r.int("damage_type") as i32,
        max_range: r.num("max_range"),
        pellets: r.int("pellets"),
        fixed_pattern: r.flag("fixed_pattern"),
        speed: r.num("speed"),
        min_speed: r.num("min_speed"),
        gravity_scale: r.num("gravity_scale"),
        radius: r.num("radius"),
        life_ticks: r.int("life_ticks"),
        splash_radius: r.num("splash_radius"),
        splash_damage: r.num("splash_damage"),
        splash_type: r.int("splash_type") as i32,
        splash_hurts_owner: r.flag("splash_hurts_owner"),
    }
}

/// `action`: 0 hitscan, 1 melee, 2 projectile, 3 thrown, 4 beam, 5 the game's own script.
fn action(r: &mut Read) -> Action {
    let code = r.int("action");
    let (arc_degrees, rays) = (r.num_or("arc_degrees", 0.0), r.int_or("rays", 1));
    let projectile = r.int_or("projectile", -1) as i32;
    let (fuse_ticks, cook_speed) = (r.int_or("fuse_ticks", 0), r.flag_or("cook_speed", false));
    let (ramp_ticks, ramp_from) = (r.int_or("ramp_ticks", 0), r.num_or("ramp_from", 1.0));
    match code {
        0 => Action::Hitscan,
        1 => Action::Melee { arc_degrees, rays },
        2 => Action::Projectile { projectile },
        3 => Action::Thrown {
            projectile,
            fuse_ticks,
            cook_speed,
        },
        4 => Action::Beam {
            ramp_ticks,
            ramp_from,
        },
        5 => Action::Script,
        _ => {
            r.wrong.push(format!("action {code} is unknown"));
            Action::Script
        }
    }
}

/// `recoil`: `[pattern, pitch, yaw, vertical, horizontal]`, then the row of `gs_sim_weapon::shot::Recoil`.
fn recoil(r: &mut Read) -> Option<RecoilRow> {
    let held = row(r, "recoil")?;
    let v = held.as_slice();
    let read = v.get(5..).and_then(Recoil::from_row);
    let Some(inner) = read else {
        r.wrong.push(format!("recoil has {} values", v.len()));
        return None;
    };
    Some(RecoilRow {
        pattern: v[0] != 0.0,
        row: inner,
        pitch: v[1],
        yaw: v[2],
        vertical: v[3],
        horizontal: v[4],
    })
}

fn modes(r: &mut Read, fallback: Mode) -> Vec<Mode> {
    let codes = r.maybe::<PackedInt64Array>("modes").unwrap_or_default();
    let mut out = Vec::with_capacity(codes.len());
    for code in codes.as_slice() {
        match Mode::of(*code) {
            Some(m) => out.push(m),
            None => r.wrong.push(format!("modes holds {code}")),
        }
    }
    if out.is_empty() {
        out.push(fallback);
    }
    out
}

fn ads(r: &mut Read) -> Option<Ads> {
    let held = row(r, "ads")?;
    let v = held.as_slice();
    if v.len() < 6 {
        r.wrong.push(format!("ads has {} values", v.len()));
        return None;
    }
    Some(Ads {
        seconds: v[0],
        move_speed: v[1],
        spread: v[2],
        recoil: v[3],
        fire_min: v[4],
        scoped: v[5] != 0.0,
    })
}

/// `[view scale, reach, margin, max, floor look, cast, spread, impulse, lean]`.
fn wall(r: &mut Read) -> Option<WallGun> {
    let held = row(r, "wall_row")?;
    let &[
        view_scale,
        reach,
        margin,
        cap,
        floor_look,
        cast,
        spread,
        impulse,
        lean,
    ] = held.as_slice()
    else {
        r.wrong.push(format!("wall_row has {} values", held.len()));
        return None;
    };
    Some(WallGun {
        view_scale,
        reach,
        margin,
        cap,
        floor_look,
        cast,
        spread,
        impulse,
        lean,
    })
}

/// One weapon: its name (for the kill feed's reasons), its definition and how it is handled. `None` when something in it was not understood.
pub(crate) fn weapon(from: &VarDictionary, index: usize) -> Option<(String, Def, Handling)> {
    let mut read = Read::new(from);
    let r = &mut read;
    let name = r.maybe::<GString>("name").unwrap_or_default().to_string();
    let code = r.int("mode");
    let mode = Mode::of(code).unwrap_or_else(|| {
        r.wrong.push(format!("mode {code} is unknown"));
        Mode::Semi
    });
    let tuning = row(r, "tuning").and_then(|t| Tuning::from_row(t.as_slice()));
    let Some(tuning) = tuning else {
        godot_error!("GSSimWorld: weapon {index}: tuning is missing or short");
        return None;
    };
    let def = Def {
        id: r.int("id") as i32,
        slot: r.int("slot"),
        authored_rate: r.int("authored_rate"),
        modes: modes(r, mode),
        mode,
        ammo: r.int("ammo") as i32,
        cost: r.int("cost"),
        magazine: r.int("magazine"),
        reserve: r.int("reserve"),
        reserve_max: r.int("reserve_max"),
        infinite_reserve: r.flag("infinite_reserve"),
        auto_reload: r.flag("auto_reload"),
        reload_per_round: r.flag("reload_per_round"),
        use_interval_ticks: r.int("use_interval_ticks"),
        fire_buffer_seconds: r.num("fire_buffer_seconds"),
        burst_count: r.int("burst_count"),
        burst_interval_ticks: r.int("burst_interval_ticks"),
        charge_ticks: r.int("charge_ticks"),
        min_charge: r.num("min_charge"),
        charge_requires_min: r.flag("charge_requires_min"),
        charge_hold_seconds: r.num_or("charge_hold_seconds", 0.0),
        reload_ticks: r.int("reload_ticks"),
        reload_start_ticks: r.int("reload_start_ticks"),
        deploy_ticks: r.int("deploy_ticks"),
        holster_ticks: r.int("holster_ticks"),
        weight: r.num("weight"),
        action: action(r),
        ballistics: ballistics(r),
        tuning,
        recoil: recoil(r),
    };
    let handling = Handling {
        ads: ads(r),
        sprint_barrel: r
            .maybe::<Vector3>("sprint_barrel")
            .map(|v| Vec3::new(v.x, v.y, v.z)),
        wall_barrel: r.flag_or("wall_barrel", false),
        wall: wall(r),
        can_bash: r.flag_or("can_bash", false),
    };
    read.done(&format!("weapon {index}"))
        .then_some((name, def, handling))
}

/// The rules of a player's turn. `bash`: `[damage, reach, cooldown ticks, damage type, arc degrees, rays, recoil pitch,
/// recoil yaw]`, absent = nobody can.
pub(crate) fn turn_rules(from: &VarDictionary) -> Option<Rules> {
    let mut r = Read::new(from);
    let bash = row(&mut r, "bash").and_then(|held| {
        let v = held.as_slice();
        if v.len() < 8 {
            r.wrong.push(format!("bash has {} values", v.len()));
            return None;
        }
        Some(Bash {
            damage: v[0],
            reach: v[1],
            cooldown_ticks: v[2] as i64,
            damage_type: v[3] as i32,
            arc_degrees: v[4],
            rays: v[5] as i64,
            recoil: (v[6] as f32, v[7] as f32),
        })
    });
    let rules = Rules {
        settle_slack: r.int("settle_slack"),
        sprint_blocks_aim: r.flag("sprint_blocks_aim"),
        sprint_blocks_fire: r.flag("sprint_blocks_fire"),
        sprint_shot_follows_barrel: r.flag("sprint_shot_follows_barrel"),
        bash,
    };
    r.done("turn rules").then_some(rules)
}

/// One player's arsenal rules. `capacity`: the weight it can carry, absent = weapons are not weighed.
pub(crate) fn arsenal_rules(from: &VarDictionary) -> Option<ArsenalRules> {
    let mut r = Read::new(from);
    let rules = ArsenalRules {
        rate: r.int("rate"),
        max_slots: r.int("max_slots"),
        slot_capacity: r.int("slot_capacity").max(0) as usize,
        fire_buffer_seconds: r.num("fire_buffer_seconds"),
        auto_switch_on_empty: r.flag("auto_switch_on_empty"),
        reload_dry_magazine: r.flag_or("reload_dry_magazine", false),
        carry: from
            .get("capacity")
            .is_some()
            .then(|| r.num("capacity"))
            .map(|capacity| Carry { capacity }),
    };
    r.done("arsenal rules").then_some(rules)
}

pub(crate) fn damage_rules(r: &mut Read) -> DamageRules {
    DamageRules {
        friendly_fire: r.flag("friendly_fire"),
        friendly_scale: r.num("friendly_scale"),
        friendly_reflect: r.num("friendly_reflect"),
        pass_through_team_mate_at_muzzle: r.flag("pass_through_team_mate_at_muzzle"),
        pass_through_team_mates: r.flag("pass_through_team_mates"),
        self_damage: r.flag("self_damage"),
        hit_groups: r.flag("hit_groups"),
        hitzones: r.flag("hitzones"),
        critical_headshots: r.flag("critical_headshots"),
        critical_chance: r.num("critical_chance"),
        critical_scale: r.num("critical_scale"),
        falloff: r.flag("falloff"),
        minimum: r.num("minimum"),
        maximum: r.num("maximum"),
    }
}

pub(crate) fn damage_type(from: &VarDictionary, index: usize) -> Option<DamageType> {
    let mut r = Read::new(from);
    let kind = DamageType {
        name: r
            .maybe::<GString>("name")
            .map(|s| s.to_string())
            .unwrap_or_default(),
        falloff_start: r.num("falloff_start"),
        falloff_end: r.num("falloff_end"),
        falloff_floor: r.num("falloff_floor"),
        armour_share: r.num("armour_share"),
        armour_wear: r.num("armour_wear"),
        self_scale: r.num("self_scale"),
        friendly_scale: r.num("friendly_scale"),
        uses_hit_groups: r.flag("uses_hit_groups"),
        knockback_per_point: r.num("knockback_per_point"),
        lethal_is_final: r.flag("lethal_is_final"),
    };
    r.done(&format!("damage type {index}")).then_some(kind)
}

/// Everything of a player's health but the columns of the player table; what is not named keeps its default.
pub(crate) fn vitals(from: &VarDictionary) -> Option<Vitals> {
    let mut r = Read::new(from);
    let d = Vitals::default();
    let guard = Vitals {
        health: r.num_or("health", d.health),
        max_health: r.num_or("max_health", d.max_health),
        overheal_cap: r.num_or("overheal_cap", d.overheal_cap),
        armour: r.num_or("armour", d.armour),
        max_armour: r.num_or("max_armour", d.max_armour),
        alive: r.flag_or("alive", d.alive),
        invulnerable: r.flag_or("invulnerable", d.invulnerable),
        invulnerable_until: r.int_or("invulnerable_until", d.invulnerable_until),
        cannot_die: r.flag_or("cannot_die", d.cannot_die),
        last_stand: r.num_or("last_stand", d.last_stand),
        spawn_protection_ticks: r.int_or("spawn_protection_ticks", d.spawn_protection_ticks),
        regen_delay_ticks: r.int_or("regen_delay_ticks", d.regen_delay_ticks),
        last_damage_tick: r.int_or("last_damage_tick", d.last_damage_tick),
        damage_taken: r.num_or("damage_taken", d.damage_taken),
    };
    r.done("vitals").then_some(guard)
}
