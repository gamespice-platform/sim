//! The medieval pack adds stamina and knockback events to the stock sweep or projectile.
use super::{GSSimWeaponUse, Kind, Obj, shot};
use crate::stock::Stock;
use godot::prelude::*;

static MELEE: Stock = Stock::new("zz_melee.gd", &["use", "_use", "tune_float", "tune"]);
static ARROW: Stock = Stock::new("zz_projectile.gd", &["use", "_use", "tune_float", "tune"]);
static SHIELD: Stock = Stock::new("zz_shield.gd", &["use", "_use", "tune_float", "tune"]);
static DEF: Stock = Stock::new("gs_weapon_def.gd", &["param_float"]);
static OUTCOME: Stock = Stock::new("gs_weapon_outcome.gd", &["add_event"]);

#[derive(Clone, Copy)]
pub(super) enum Use {
    Melee,
    Projectile,
    Shield,
}

pub(super) fn stock(behaviour: &Obj) -> Option<Use> {
    for (script, kind) in [
        (&SHIELD, Use::Shield),
        (&ARROW, Use::Projectile),
        (&MELEE, Use::Melee),
    ] {
        if script.extends(behaviour) {
            return (script.own(behaviour) == 0).then_some(kind);
        }
    }
    None
}

fn param(def: &Obj, name: &str, fallback: f64) -> f64 {
    if DEF.own(def) != 0 {
        return def
            .clone()
            .call("param_float", vslice![StringName::from(name), fallback])
            .to();
    }
    def.get("params")
        .to::<VarDictionary>()
        .get(&StringName::from(name))
        .and_then(|v| {
            v.try_to::<f64>()
                .ok()
                .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
        })
        .unwrap_or(fallback)
}

fn tune(behaviour: &Obj, key: &str, fallback: f64) -> f64 {
    let Some(def) = crate::game_frame::obj(behaviour, "def") else {
        return fallback;
    };
    if let Some(tuning) = crate::game_frame::obj(&def, "tuning")
        && tuning
            .get_property_list()
            .iter_shared()
            .any(|p| p.get("name").is_some_and(|n| n.to_string() == key))
    {
        let value = tuning.get(key);
        if !value.is_nil() {
            return value.try_to_relaxed::<f64>().unwrap_or(fallback);
        }
    }
    param(&def, key, fallback)
}

fn event(out: &mut Obj, row: VarDictionary) {
    if OUTCOME.own(out) != 0 {
        out.call("add_event", vslice![row]);
    } else {
        out.get("events").to::<Array<VarDictionary>>().push(&row);
    }
}

pub(super) fn use_weapon(behaviour: &Obj, ctx: &Obj, kind: Use) -> Option<Obj> {
    let projectile = matches!(kind, Use::Projectile);
    let mut out = shot(
        behaviour,
        ctx,
        if projectile {
            Kind::Projectile
        } else {
            Kind::Melee
        },
    )?;
    if ctx.get("replayed").booleanize() {
        return Some(out);
    }
    let cost = tune(behaviour, "stamina_cost", 0.0);
    if cost > 0.0 {
        let scale = if projectile {
            ctx.get("charge").to::<f64>()
        } else {
            1.0
        };
        event(
            &mut out,
            vdict! { "type" => "stamina", "cost" => cost * scale },
        );
    }
    if matches!(kind, Use::Shield) {
        event(
            &mut out,
            vdict! {
                "type" => "knockback", "impulse" => tune(behaviour, "knockback", 6.0),
                "direction" => &ctx.get("direction"),
            },
        );
    }
    Some(out)
}

#[godot_api(secondary)]
impl GSSimWeaponUse {
    #[func]
    fn medieval_use(behaviour: Obj, ctx: Obj, kind: StringName) -> Option<Obj> {
        let kind = match kind.to_string().as_str() {
            "shield" => Use::Shield,
            "projectile" => Use::Projectile,
            _ => Use::Melee,
        };
        use_weapon(&behaviour, &ctx, kind)
    }

    #[func]
    fn shield_covers(def: Obj, facing: Vector3, source: Vector3) -> bool {
        let forward = Vector3::new(facing.x, 0., facing.z);
        let incoming = Vector3::new(source.x, 0., source.z);
        if forward.length_squared() < 0.0001 || incoming.length_squared() < 0.0001 {
            return false;
        }
        let half = param(&def, "block_arc_degrees", 120.0) * 0.5;
        f64::from(forward.angle_to(incoming)).to_degrees() <= half
    }

    #[func]
    fn shield_reduced(
        def: Option<Obj>,
        damage: f64,
        facing: Vector3,
        source: Vector3,
        blocking: bool,
    ) -> f64 {
        let Some(def) = def else { return damage };
        if !blocking || !Self::shield_covers(def.clone(), facing, source) {
            return damage;
        }
        damage * (1.0 - param(&def, "block_reduction", 0.0).clamp(0., 1.))
    }

    #[func]
    fn shield_cost(def: Obj, stopped: f64) -> f64 {
        stopped * param(&def, "block_stamina_per_damage", 0.0)
    }
}
