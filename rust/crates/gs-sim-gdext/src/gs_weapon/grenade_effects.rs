//! The utility grenade's blast, its blind clock, and its handoff to the host.
use super::grenade::GSSimGrenade;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;
type Obj = Gd<Object>;

static LEDGER: Stock = Stock::new(
    "gs_blind_ledger.gd",
    &["tick", "blind", "strength", "remaining", "is_blind"],
);
static ZONES: Stock = Stock::new("gs_utility_zones.gd", &["tick", "_emit"]);
#[cfg(feature = "motor")]
static FC: Stock = Stock::new("fc_grenades.gd", &["_victims", "_damage", "_blocked"]);

fn number(v: Option<Variant>) -> f64 {
    v.and_then(|v| v.try_to_relaxed().ok()).unwrap_or_default()
}

fn remaining(ledger: &Obj, victim: i64) -> f64 {
    let ends = ledger.get("_ends").to::<VarDictionary>();
    (number(ends.get(victim)) - ledger.get("_now").to::<f64>()).max(0.0)
}

fn blind(ledger: &mut Obj, victim: i64, seconds: f64, strength: f64) -> (f64, f64) {
    if !LEDGER.extends(ledger) || LEDGER.own(ledger) & 30 != 0 {
        let left = ledger
            .call("blind", vslice![victim, seconds, strength])
            .to();
        if ledger.has_method("strength") {
            return (left, ledger.call("strength", vslice![victim]).to());
        }
        let held = ledger.get("_strengths").to::<VarDictionary>();
        let lasts = remaining(ledger, victim) > 0.0;
        return (left, if lasts { number(held.get(victim)) } else { 0.0 });
    }
    let mut ends = ledger.get("_ends").to::<VarDictionary>();
    let mut strengths = ledger.get("_strengths").to::<VarDictionary>();
    let now = ledger.get("_now").to::<f64>();
    let end = (now + seconds.max(0.0)).min(now + ledger.get("max_seconds").to::<f64>());
    let end = number(ends.get(victim)).max(end);
    let strength = number(strengths.get(victim)).max(strength.clamp(0.0, 1.0));
    strengths.set(victim, strength);
    ends.set(victim, end);
    let left = remaining(ledger, victim);
    (left, if left > 0.0 { strength } else { 0.0 })
}

pub(crate) fn tick(zones: &mut Obj, delta: f64) {
    if !ZONES.extends(zones) || ZONES.own(zones) & 1 != 0 {
        zones.call("tick", vslice![delta]);
        return;
    }
    GSSimGrenade {}.utility_tick(zones.clone(), delta);
}

pub(super) fn victims(call: &Callable) -> VarArray {
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if let Some(victims) = crate::zz::hazards::grenade_victims(call) {
        return victims;
    }
    #[cfg(feature = "motor")]
    if call.method_name() == Some("_victims".into())
        && let Some(owner) = call.object()
        && FC.extends(&owner)
        && FC.own(&owner) & 1 == 0
        && let Ok(native) = owner
            .get("_native")
            .try_to::<Gd<crate::fc_server::near::GSSimFcNear>>()
    {
        return native.bind().victims(owner);
    }
    call.call(&[])
        .try_to::<AnyArray>()
        .map(crate::any_dict::array)
        .unwrap_or_default()
}

pub(super) fn damage(
    call: &Callable,
    by: i64,
    to: i64,
    amount: f64,
    kind: &Variant,
    weapon: &StringName,
) {
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if crate::zz::hazards::grenade_damage(call, by, to, amount, kind, weapon) {
        return;
    }
    #[cfg(feature = "motor")]
    if call.method_name() == Some("_damage".into())
        && let Some(owner) = call.object()
        && FC.extends(&owner)
        && FC.own(&owner) & 2 == 0
        && let Ok(game) = owner.get("game").try_to::<Obj>()
        && let Ok(mut combat) = game.get("combat").try_to::<Obj>()
    {
        let kind = crate::gs_combat::direct::kind(&mut combat, kind.to());
        if let Some(mut hit) = crate::gs_combat::direct::make(by, to, amount, kind) {
            hit.set("tick", &game.get("_tick"));
            crate::gs_combat::direct::apply(&mut combat, hit)
        }
        return;
    }
    call.call(vslice![by, to, amount, *kind, *weapon]);
}

fn blast(g: &Obj, def: &Obj, rows: VarArray, los: &Callable) -> Array<VarDictionary> {
    blast_seen(g, def, rows, |at, eye| {
        !los.is_valid() || los.call(vslice![at, eye]).booleanize()
    })
}

/// [`blast`] with the line of sight asked in Rust: `sees(centre, eye)`.
pub(crate) fn blast_seen(
    g: &Obj,
    def: &Obj,
    rows: VarArray,
    sees: impl Fn(Vector3, Vector3) -> bool,
) -> Array<VarDictionary> {
    let params = def.get("params").to::<VarDictionary>();
    let tuning = def
        .get("tuning")
        .try_to::<Obj>()
        .ok()
        .filter(|t| !t.get("splash_radius").is_nil());
    let splash = tuning
        .as_ref()
        .map_or(0.0, |b| b.get("splash_radius").to::<f64>());
    let radius = params
        .get("effect_radius")
        .map_or(splash, |v| number(Some(v)));
    let at = g.get("position").to::<Vector3>();
    let kind = g.get("kind").to::<StringName>();
    let rules = g.get("rules").to::<Obj>();
    let owner = g.get("owner_entity").to::<i64>();
    let mut events = Array::<VarDictionary>::new();
    let mut detonation = VarDictionary::new();
    detonation.set("event", "detonated");
    detonation.set("kind", &GString::from(&kind));
    detonation.set("position", at);
    detonation.set("radius", radius);
    events.push(&detonation);
    if kind == "smoke" || kind == "incendiary" {
        let fire = kind == "incendiary";
        let mut zone = VarDictionary::new();
        zone.set("event", if fire { "fire" } else { "smoke" });
        zone.set("position", at);
        zone.set("radius", radius);
        zone.set(
            "seconds",
            &rules.get(if fire {
                "fire_seconds"
            } else {
                "smoke_seconds"
            }),
        );
        if fire {
            zone.set("dps", &rules.get("fire_dps"));
            zone.set("owner", owner);
        }
        events.push(&zone);
    }
    for row in rows.iter_shared() {
        let row = crate::any_dict::element(&row);
        let Some(id) = row.get("id").and_then(|id| id.try_to::<i64>().ok()) else {
            continue;
        };
        let feet = row.get("position").unwrap_or_default().to::<Vector3>();
        let dist = at.distance_to(feet) as f64;
        let eye = row.get("eye").unwrap_or_default().to::<Vector3>();
        if dist >= radius || !sees(at, eye) {
            continue;
        }
        let mut event = VarDictionary::new();
        if kind == "flash" {
            let facing = row.get("forward").unwrap_or_default().to::<Vector3>();
            let strength =
                (1.0 - dist / radius) * facing.dot((at - eye).normalized()).max(0.0) as f64;
            let seconds = rules.get("flash_seconds").to::<f64>() * strength;
            if seconds <= 0.0 {
                continue;
            }
            event.set("event", "blind");
            event.set("seconds", seconds);
            event.set("strength", strength);
        } else {
            let Some(b) = tuning.as_ref() else { continue };
            if dist >= splash || (id == owner && !b.get("splash_hurts_owner").booleanize()) {
                continue;
            }
            let amount = b.get("splash_damage").to::<f64>() * (1.0 - dist / splash);
            if amount <= 0.0 {
                continue;
            }
            event.set("event", "damage");
            event.set("damage", amount);
            event.set("type", &b.get("damage_type"));
        }
        event.set("victim", id);
        events.push(&event);
    }
    events
}

fn effect(
    zones: &mut Obj,
    fx: i64,
    at: Vector3,
    radius: f64,
    seconds: f64,
    victim: i64,
    strength: f64,
) {
    if ZONES.own(zones) & 2 != 0 {
        zones.call("_emit", vslice![fx, at, radius, seconds, victim, strength]);
        return;
    }
    let mut info = VarDictionary::new();
    info.set("fx", fx);
    info.set("position", at);
    info.set("radius", radius);
    info.set("seconds", seconds);
    info.set("victim", victim);
    info.set("strength", strength);
    zones.emit_signal("effect", vslice![info]);
}

#[godot_api(secondary)]
impl GSSimGrenade {
    #[func]
    fn blind_tick(&self, mut ledger: Obj, delta: f64) {
        let now = ledger.get("_now").to::<f64>() + delta;
        ledger.set("_now", &now.to_variant());
        if let Ok(ends) = ledger
            .get("_ends")
            .try_to::<godot::builtin::AnyDictionary>()
            && !ends.is_empty()
        {
            self.see_again(ends, ledger.get("_strengths").to(), now);
        }
    }

    #[func]
    fn line_of_sight(&self, from: Vector3, to: Vector3, blocked: Callable) -> bool {
        let delta = to - from;
        let dist = delta.length();
        if dist <= 0.0 {
            return true;
        }
        let direction = delta / dist;
        if blocked.method_name() == Some("_blocked".into())
            && let Some(owner) = blocked.object()
        {
            #[cfg(feature = "motor")]
            if FC.extends(&owner)
                && FC.own(&owner) & 4 == 0
                && let Ok(game) = owner.get("game").try_to::<Obj>()
                && let Ok(combat) = game.get("combat").try_to::<Obj>()
            {
                return !crate::gs_combat::resolve::bullets::blocked(
                    &combat,
                    from,
                    direction,
                    f64::from(dist),
                );
            }
            #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
            {
                static ZZ: Stock = Stock::new("zz_grenades.gd", &["_blocked"]);
                static GAME: Stock = Stock::new("zz_game.gd", &["ray_hit"]);
                if ZZ.extends(&owner)
                    && ZZ.own(&owner) == 0
                    && let Ok(game) = owner.get("game").try_to::<Gd<Node3D>>()
                    && GAME.own(&game) == 0
                {
                    let Some(mut space) = game
                        .get_world_3d()
                        .and_then(|world| world.get_direct_space_state())
                    else {
                        return true;
                    };
                    let mut ray = godot::classes::PhysicsRayQueryParameters3D::new_gd();
                    ray.set_from(from);
                    ray.set_to(to);
                    ray.set_collision_mask(
                        crate::zz_asks::world_mask(&game.clone().upcast()) as u32
                    );
                    return space.intersect_ray(&ray).is_empty();
                }
            }
        }
        !blocked.call(vslice![from, direction, dist]).booleanize()
    }

    #[func]
    pub(super) fn utility_tick(&self, zones: Obj, delta: f64) {
        if let Ok(mut ledger) = zones.get("ledger").try_to::<Obj>() {
            if !LEDGER.extends(&ledger) || LEDGER.own(&ledger) & 1 != 0 {
                ledger.call("tick", vslice![delta]);
            } else {
                self.blind_tick(ledger, delta)
            }
        }
        if !zones.get("_smokes").to::<Array<VarDictionary>>().is_empty()
            || !zones.get("_fires").to::<Array<VarDictionary>>().is_empty()
        {
            self.zones(zones, delta, 0.5, 2.0, "fire".into())
        }
    }

    #[func]
    pub(crate) fn from_spawn(class: Obj, spawn: Obj, def: Obj, rules: Obj) -> Obj {
        let mut class = class;
        let mut g = class.call("new", &[]).to::<Obj>();
        let params = def.get("params").to::<VarDictionary>();
        let kind = params.get("kind").map_or_else(
            || StringName::from("frag"),
            |v| StringName::from(&v.stringify()),
        );
        g.set("kind", &kind.to_variant());
        g.set("spawn", &spawn.to_variant());
        g.set("rules", &rules.to_variant());
        for name in ["explode_on_impact", "sticks"] {
            g.set(
                name,
                &params
                    .get(name)
                    .is_some_and(|v| v.booleanize())
                    .to_variant(),
            )
        }
        for (name, key) in [
            ("position", "origin"),
            ("velocity", "velocity"),
            ("fuse", "fuse_ticks"),
            ("owner_entity", "owner_entity"),
        ] {
            g.set(name, &spawn.get(key))
        }
        g.set(
            "gravity",
            &(9.8 * spawn.get("gravity_scale").to::<f64>()).to_variant(),
        );
        g
    }

    #[func]
    fn blast_events(g: Obj, def: Obj, rows: AnyArray, los: Callable) -> Array<VarDictionary> {
        blast(&g, &def, crate::any_dict::array(rows), &los)
    }

    #[func]
    pub(crate) fn detonate(mut zones: Obj, g: Obj, def: Obj) -> Array<VarDictionary> {
        let gather = zones.get("victims").to::<Callable>();
        let rows = if gather.is_valid() {
            victims(&gather)
        } else {
            VarArray::new()
        };
        let events = blast(&g, &def, rows, &zones.get("los").to());
        let at = g.get("position").to::<Vector3>();
        for ev in events.iter_shared() {
            let seconds = number(ev.get("seconds"));
            let radius = number(ev.get("radius"));
            let victim = ev.get("victim").map_or(0, |v| v.to::<i64>());
            match ev
                .get("event")
                .unwrap_or_default()
                .stringify()
                .to_string()
                .as_str()
            {
                "blind" => {
                    let mut ledger = zones.get("ledger").to::<Obj>();
                    let (left, strength) =
                        blind(&mut ledger, victim, seconds, number(ev.get("strength")));
                    effect(&mut zones, 2, at, 0.0, left, victim, strength)
                }
                "smoke" => {
                    let mut smoke = VarDictionary::new();
                    smoke.set("left", seconds);
                    zones
                        .get("_smokes")
                        .to::<Array<VarDictionary>>()
                        .push(&smoke);
                    effect(&mut zones, 0, at, radius, seconds, 0, 1.0)
                }
                "fire" => {
                    let mut fire = VarDictionary::new();
                    fire.set("position", at);
                    fire.set("radius", radius);
                    fire.set("left", seconds);
                    fire.set("dps", &ev.get("dps").unwrap_or_default());
                    fire.set("owner", &ev.get("owner").unwrap_or_default());
                    fire.set("pulse", 0.0);
                    zones.get("_fires").to::<Array<VarDictionary>>().push(&fire);
                    effect(&mut zones, 1, at, radius, seconds, 0, 1.0)
                }
                "damage" if zones.get("apply_blast_damage").booleanize() => {
                    let call = zones.get("damage").to::<Callable>();
                    if call.is_valid() {
                        damage(
                            &call,
                            g.get("owner_entity").to(),
                            victim,
                            number(ev.get("damage")),
                            &ev.get("type").unwrap_or_default(),
                            &def.get("id").to(),
                        )
                    }
                }
                _ => {}
            }
        }
        events
    }
}
