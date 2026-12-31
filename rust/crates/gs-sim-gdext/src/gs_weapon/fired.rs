//! What the native world fired in a tick, as the `GSWeaponOutcome`s an arsenal answers. One call a tick builds all of
//! them, with the owning arsenal’s round and cached penetration data.

use crate::names::{held, names, read, write};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// Columns of a row of `GSSimWorld.fired`.
const FIRED: usize = 44;
const KINDS: [&str; 6] = ["none", "shot", "swing", "beam", "spawn", "throw"];
const SHOT: i64 = 1;
const SWING: i64 = 2;
const BEAM: i64 = 3;
const SPAWN: i64 = 4;
const THROW: i64 = 5;

names!(Keys {
    new,
    // an outcome
    kind,
    used,
    recoil,
    recoil_recovery,
    recoil_signed,
    shots,
    spawns,
    events,
    append,
    // a shot and a spawn
    weapon_id,
    attacker,
    tick,
    index,
    origin,
    direction,
    damage,
    damage_type,
    max_range,
    spread,
    splash_radius,
    splash_damage,
    splash_type,
    splash_hurts_owner,
    pellet_count,
    pellets,
    fixed_pattern,
    deferred,
    penetration,
    ammo,
    id,
    velocity,
    owner_entity,
    gravity_scale,
    radius,
    life_ticks,
    fuse_ticks,
    meta,
    set,
    // a definition and an arsenal
    tuning,
    muzzle_velocity,
    enabled,
    ballistics_rules,
    loaded_ammo,
    ammo_types,
    _types,
    _slots,
    _current,
    def,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSWeaponNativeWorld`'s outcomes. [`setup`](Self::setup) once with the script classes, then
/// [`outcomes`](Self::outcomes) a tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponFired {
    outcome: Option<Gd<Object>>,
    shot: Option<Gd<Object>>,
    spawn: Option<Gd<Object>>,
}

/// The catalogue the rows' numbers point into.
struct Lists {
    defs: AnyArray,
    types: AnyArray,
    projectiles: AnyArray,
}

fn at(list: &AnyArray, number: f64) -> Variant {
    let n = number as i64;
    if n < 0 || n as usize >= list.len() {
        return Variant::nil();
    }
    list.at(n as usize)
}

fn object(v: &Variant) -> Option<Gd<Object>> {
    v.try_to::<Option<Gd<Object>>>().ok().flatten()
}

fn make(class: Option<&Gd<Object>>, k: &Keys) -> Option<Gd<Object>> {
    object(&class?.clone().call(&k.new, &[]))
}

/// Appends to an array property in place, as the script's `add_*` do.
fn push(of: &Gd<Object>, list: &StringName, value: &Variant, k: &Keys) {
    of.get(list).call(&k.append, std::slice::from_ref(value));
}

fn event(of: &Gd<Object>, what: &str, weapon: &str, k: &Keys) {
    let mut e = VarDictionary::new();
    e.set(&"event".to_variant(), &what.to_variant());
    e.set(&"weapon".to_variant(), &weapon.to_variant());
    push(of, &k.events, &e.to_variant(), k);
}

fn vector(f: &[f64], from: usize) -> Vector3 {
    Vector3::new(f[from] as f32, f[from + 1] as f32, f[from + 2] as f32)
}

fn name_of(of: &Gd<Object>, k: &Keys) -> StringName {
    read(of, &k.id)
}

/// The value of a dictionary property at a name.
fn entry(of: &Gd<Object>, dict: &StringName, key: &StringName) -> Variant {
    let held = of.get(dict).try_to::<AnyDictionary>();
    held.ok()
        .and_then(|d| d.get(&key.to_variant()))
        .unwrap_or_default()
}

static TYPES: crate::stock::Stock = crate::stock::Stock::new(
    "gs_weapon_ammo_types.gd",
    &["type_for_weapon", "_scan_for_weapon", "ids"],
);
static ROUND: crate::stock::Stock = crate::stock::Stock::new(
    "gs_weapon_ammo_type.gd",
    &["shared_penetration", "make_penetration"],
);

fn ammo_for(types: &mut Gd<Object>, weapon: &StringName) -> Option<Gd<Object>> {
    let mut cache = types.get("_for_weapon").to::<VarDictionary>();
    if let Some(found) = cache.get(weapon) {
        return object(&found);
    }
    let mut chosen = None;
    if TYPES.own(types) & 2 != 0 {
        chosen = object(&types.call("_scan_for_weapon", vslice![*weapon]));
    } else {
        let rows = types.get("_types").to::<VarDictionary>();
        let ordered = if TYPES.own(types) & 4 != 0 {
            types.call("ids", &[]).to::<Array<StringName>>()
        } else {
            let mut ids: Vec<_> = rows
                .keys_array()
                .iter_shared()
                .map(|v| v.to::<StringName>())
                .collect();
            ids.sort_by_key(|id| id.to_string());
            Array::from(ids.as_slice())
        };
        let name = GString::from(weapon);
        for id in ordered.iter_shared() {
            let Some(round) = rows.get(&id).and_then(|v| object(&v)) else {
                continue;
            };
            if round
                .get("guns")
                .to::<PackedStringArray>()
                .as_slice()
                .contains(&name)
            {
                chosen = Some(round);
                break;
            }
            if chosen.is_none() && round.get("is_default").booleanize() {
                chosen = Some(round)
            }
        }
    }
    cache.set(weapon, &chosen.to_variant());
    chosen
}

fn shared(round: &mut Gd<Object>) -> Option<Gd<Object>> {
    if let Some(hit) = object(&round.get("_shared_pen")) {
        return Some(hit);
    }
    if round.get("penetration").to::<f64>() <= 0.0 {
        return None;
    }
    let made = if ROUND.own(round) & 2 != 0 {
        object(&round.call("make_penetration", &[]))
    } else {
        penetration(round)
    };
    round.set("_shared_pen", &made.to_variant());
    made
}

fn penetration(round: &Gd<Object>) -> Option<Gd<Object>> {
    if round.get("penetration").to::<f64>() <= 0.0 {
        return None;
    }
    let mut class = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_combat/core/gs_penetration.gd",
    )
    .ok()?;
    let mut pen = class.call("new", &[]).try_to::<Gd<Object>>().ok()?;
    pen.set("power", &round.get("penetration"));
    for field in [
        "max_depth",
        "default_resistance",
        "body_cost",
        "min_damage",
        "max_passes",
        "ricochet_materials",
        "ricochet_angle",
        "ricochet_keep",
        "speed",
        "reference_speed",
    ] {
        pen.set(field, &round.get(field));
    }
    let mut materials = round
        .get("materials")
        .to::<VarDictionary>()
        .duplicate_shallow();
    let defaults = round
        .get_script()?
        .get_script_constant_map()
        .get("DEFAULT_MATERIALS")?
        .to::<VarDictionary>();
    for (name, value) in defaults.iter_shared() {
        if !materials.contains_key(&name) && !materials.contains_key(name.stringify()) {
            materials.set(&name, &value)
        }
    }
    pen.set("materials", &materials.to_variant());
    let mut zones = class
        .get_script_constant_map()
        .get("DEFAULT_BODY_ZONES")?
        .to::<VarDictionary>()
        .duplicate_shallow();
    for (name, value) in round.get("body_zones").to::<VarDictionary>().iter_shared() {
        zones.set(&name, &value)
    }
    pen.set("body_zones", &zones.to_variant());
    Some(pen)
}

/// The round a weapon fires: the one loaded, else the catalogue's answer, which it keeps per weapon.
fn round_for(
    arsenal: &Gd<Object>,
    weapon: &StringName,
    loaded: &StringName,
    k: &Keys,
) -> Option<Gd<Object>> {
    let mut types = held::<Object>(arsenal, &k.ammo_types)?;
    if !loaded.is_empty()
        && let Some(round) = object(&entry(&types, &k._types, loaded))
    {
        return Some(round);
    }
    if !TYPES.extends(&types) || TYPES.own(&types) & 1 != 0 {
        return object(&types.call("type_for_weapon", vslice![*weapon]));
    }
    ammo_for(&mut types, weapon)
}

pub(crate) fn loaded_round(arsenal: &Gd<Object>, weapon: &StringName) -> Option<Gd<Object>> {
    static STOCK: crate::stock::Stock =
        crate::stock::Stock::new("gs_weapon_arsenal.gd", &["round_for", "ammo_of"]);
    if !STOCK.extends(arsenal) || STOCK.own(arsenal) != 0 {
        return object(&arsenal.clone().call("round_for", vslice![*weapon]));
    }
    KEYS.with(|k| {
        let loaded = entry(arsenal, &k.loaded_ammo, weapon)
            .try_to::<StringName>()
            .unwrap_or_default();
        round_for(arsenal, weapon, &loaded, k)
    })
}

/// [`stamp`] for a shot built elsewhere.
pub(crate) fn load_round(
    shot: &mut Gd<Object>,
    arsenal: &Gd<Object>,
    weapon: &StringName,
    tuning: Option<&Gd<Object>>,
) {
    KEYS.with(|k| stamp(shot, arsenal, weapon, tuning, k));
}

/// The loaded round on a shot: a simulated bullet flies it, or it says what the ray goes through.
fn stamp(
    shot: &mut Gd<Object>,
    arsenal: &Gd<Object>,
    weapon: &StringName,
    tuning: Option<&Gd<Object>>,
    k: &Keys,
) {
    let loaded = entry(arsenal, &k.loaded_ammo, weapon)
        .try_to::<StringName>()
        .unwrap_or_default();
    let simulated = held::<Object>(arsenal, &k.ballistics_rules)
        .is_some_and(|r| read::<bool>(&r, &k.enabled))
        && tuning.is_some_and(|b| read::<f64>(b, &k.muzzle_velocity) > 0.0);
    if simulated {
        write(shot, &k.deferred, true);
        if !loaded.is_empty() {
            shot.set_meta(&k.ammo, &loaded.to_variant());
        }
        return;
    }
    let Some(mut round) = round_for(arsenal, weapon, &loaded, k) else {
        return;
    };
    let pen = if !ROUND.extends(&round) || ROUND.own(&round) & 1 != 0 {
        object(&round.call("shared_penetration", &[]))
    } else {
        shared(&mut round)
    };
    write(shot, &k.penetration, pen);
    let id = name_of(&round, k);
    shot.set_meta(&k.ammo, &id.to_variant());
}

impl GSSimWeaponFired {
    fn start(&self, kind: i64, k: &Keys) -> Option<Gd<Object>> {
        let mut out = make(self.outcome.as_ref(), k)?;
        write(&mut out, &k.kind, StringName::from(KINDS[kind as usize]));
        Some(out)
    }

    fn row(
        &self,
        f: &[f64],
        rays: &[Vector3],
        arsenal: &Gd<Object>,
        lists: &Lists,
        k: &Keys,
    ) -> Option<Gd<Object>> {
        let kind = f[1] as i64;
        let def = object(&at(&lists.defs, f[2]))?;
        let mut out = self.start(kind, k)?;
        write(&mut out, &k.used, true);
        write(
            &mut out,
            &k.recoil,
            Vector2::new(f[21] as f32, f[22] as f32),
        );
        write(&mut out, &k.recoil_recovery, f[23]);
        write(&mut out, &k.recoil_signed, f[24] != 0.0);
        let weapon = name_of(&def, k);
        if kind == SPAWN || kind == THROW {
            let spawn = self.launched(f, kind == THROW, lists, k)?;
            push(&out, &k.spawns, &spawn.to_variant(), k);
            if f[42] != 0.0 {
                event(&out, "cooked_off", &weapon.to_string(), k);
            }
            return Some(out);
        }
        let shot = self.ray(f, rays, arsenal, &def, &weapon, lists, k)?;
        push(&out, &k.shots, &shot.to_variant(), k);
        Some(out)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one row and what its numbers point into"
    )]
    fn ray(
        &self,
        f: &[f64],
        rays: &[Vector3],
        arsenal: &Gd<Object>,
        def: &Gd<Object>,
        weapon: &StringName,
        lists: &Lists,
        k: &Keys,
    ) -> Option<Gd<Object>> {
        let kind = f[1] as i64;
        let mut shot = make(self.shot.as_ref(), k)?;
        write(&mut shot, &k.weapon_id, weapon.clone());
        write(&mut shot, &k.attacker, f[0] as i64);
        write(&mut shot, &k.tick, f[5] as i64);
        write(&mut shot, &k.index, f[4] as i64);
        write(&mut shot, &k.origin, vector(f, 6));
        write(&mut shot, &k.direction, vector(f, 9));
        write(&mut shot, &k.damage, f[12]);
        shot.set(&k.damage_type, &at(&lists.types, f[13]));
        write(&mut shot, &k.max_range, f[14]);
        write(&mut shot, &k.spread, f[15]);
        write(&mut shot, &k.splash_radius, f[17]);
        write(&mut shot, &k.splash_damage, f[18]);
        shot.set(&k.splash_type, &at(&lists.types, f[19]));
        write(&mut shot, &k.splash_hurts_owner, f[20] != 0.0);
        let to = (f[26].max(0.0) as usize).min(rays.len());
        let from = (f[25].max(0.0) as usize).min(to);
        let pellets: Array<Vector3> = rays[from..to].iter().copied().collect();
        write(&mut shot, &k.pellet_count, (to - from) as i64);
        write(&mut shot, &k.pellets, pellets);
        // Only `GSWeaponBallistics` has a muzzle velocity; another tuning has neither pattern nor round.
        let b = held::<Object>(def, &k.tuning).filter(|t| !t.get(&k.muzzle_velocity).is_nil());
        let fixed = kind == SWING || b.as_ref().is_some_and(|b| read(b, &k.fixed_pattern));
        write(&mut shot, &k.fixed_pattern, fixed);
        if kind == SHOT
            && let Some(b) = &b
        {
            stamp(&mut shot, arsenal, weapon, Some(b), k);
        }
        Some(shot)
    }

    fn launched(&self, f: &[f64], thrown: bool, lists: &Lists, k: &Keys) -> Option<Gd<Object>> {
        let mut s = make(self.spawn.as_ref(), k)?;
        s.set(&k.id, &at(&lists.projectiles, f[30]));
        write(&mut s, &k.origin, vector(f, 31));
        write(&mut s, &k.velocity, vector(f, 34));
        write(&mut s, &k.owner_entity, f[0] as i64);
        write(&mut s, &k.tick, f[5] as i64);
        write(&mut s, &k.damage, f[12]);
        s.set(&k.damage_type, &at(&lists.types, f[13]));
        write(&mut s, &k.splash_radius, f[17]);
        write(&mut s, &k.splash_damage, f[18]);
        write(&mut s, &k.gravity_scale, f[37]);
        write(&mut s, &k.radius, f[38]);
        write(&mut s, &k.life_ticks, f[39] as i64);
        let (key, value) = if thrown {
            write(&mut s, &k.fuse_ticks, f[40] as i64);
            ("cooked_ticks", (f[41] as i64).to_variant())
        } else {
            ("charge", f[43].to_variant())
        };
        s.get(&k.meta).to::<VarDictionary>().set(key, &value);
        Some(s)
    }

    /// The outcome of a beam that ended with nothing fired.
    fn ended(&self, arsenal: &Gd<Object>, k: &Keys) -> Option<Gd<Object>> {
        let mut out = self.start(BEAM, k)?;
        write(&mut out, &k.used, false);
        let slots = arsenal.get(&k._slots).try_to::<AnyDictionary>().ok();
        let weapon = slots
            .and_then(|s| s.get(&arsenal.get(&k._current)))
            .and_then(|slot| object(&slot))
            .and_then(|slot| held::<Object>(&slot, &k.def))
            .map(|def| name_of(&def, k).to_string())
            .unwrap_or_default();
        event(&out, "beam_stopped", &weapon, k);
        Some(out)
    }
}

#[godot_api]
impl GSSimWeaponFired {
    #[func]
    fn ammo_for(mut types: Gd<Object>, weapon: StringName) -> Option<Gd<Object>> {
        ammo_for(&mut types, &weapon)
    }

    #[func]
    fn shared_penetration(mut round: Gd<Object>) -> Option<Gd<Object>> {
        shared(&mut round)
    }

    #[func]
    fn make_penetration(round: Gd<Object>) -> Option<Gd<Object>> {
        penetration(&round)
    }

    /// The classes outcomes are made of: `GSWeaponOutcome`, `GSShot` and `GSWeaponSpawn`.
    #[func]
    pub(crate) fn setup(&mut self, outcome: Gd<Object>, shot: Gd<Object>, spawn: Gd<Object>) {
        crate::calls::hit("GSSimWeaponFired.setup");
        (self.outcome, self.shot, self.spawn) = (Some(outcome), Some(shot), Some(spawn));
    }

    /// Fills `into[id]` with what each arsenal fired and `rows[id]` with the row of `fired` it came from. `rays` are
    /// the world's pellets, `stopped` whose beam ended.
    #[func]
    #[expect(
        clippy::too_many_arguments,
        reason = "the world's lists and the catalogue's, handed over once a tick"
    )]
    pub(crate) fn outcomes(
        &self,
        fired: PackedFloat64Array,
        rays: PackedVector3Array,
        stopped: PackedInt64Array,
        arsenals: AnyDictionary,
        defs: AnyArray,
        types: AnyArray,
        projectiles: AnyArray,
        into: AnyDictionary,
        rows: AnyDictionary,
    ) {
        crate::calls::hit("GSSimWeaponFired.outcomes");
        if fired.is_empty() && stopped.is_empty() {
            return;
        }
        let lists = Lists {
            defs,
            types,
            projectiles,
        };
        let seated = |id: i64| arsenals.get(&id.to_variant()).and_then(|v| object(&v));
        // `AnyDictionary` has no `set`; the engine's own, on the Variant, writes to the same dictionary.
        let (into_at, rows_at) = (into.to_variant(), rows.to_variant());
        KEYS.with(|k| {
            for (number, f) in fired.as_slice().as_chunks::<FIRED>().0.iter().enumerate() {
                let (id, kind) = (f[0] as i64, f[1] as i64);
                if !(SHOT..=THROW).contains(&kind) {
                    continue;
                }
                let Some(arsenal) = seated(id) else { continue };
                if let Some(out) = self.row(f, rays.as_slice(), &arsenal, &lists, k) {
                    into_at.call(&k.set, &[id.to_variant(), out.to_variant()]);
                    rows_at.call(
                        &k.set,
                        &[id.to_variant(), ((number * FIRED) as i64).to_variant()],
                    );
                }
            }
            for &id in stopped.as_slice() {
                if into.contains_key(&id.to_variant()) {
                    continue;
                }
                if let Some(out) = seated(id).and_then(|arsenal| self.ended(&arsenal, k)) {
                    into_at.call(&k.set, &[id.to_variant(), out.to_variant()]);
                }
            }
        });
    }
}
