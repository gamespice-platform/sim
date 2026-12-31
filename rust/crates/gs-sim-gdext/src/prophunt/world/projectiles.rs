//! A projectile has one launch and one blast. Both share the combat manager's passage policy.
use super::{GSSimPhProjectiles, Obj, flag, obj, whole};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Script;
use godot::prelude::*;
static FLIGHT: Stock = Stock::new(
    "ph_projectiles.gd",
    &[
        "accept",
        "launch",
        "_passes_at_launch",
        "_sticks",
        "_detonate",
    ],
);
fn shot(spawn: &Obj) -> Option<Obj> {
    let mut class = try_load::<Script>("res://addons/gs_combat/core/gs_shot.gd").ok()?;
    let mut shot = class.call("new", &[]).try_to::<Obj>().ok()?;
    shot.set("weapon_id", &spawn.get("id"));
    shot.set("attacker", &spawn.get("owner_entity"));
    shot.set("tick", &spawn.get("tick"));
    shot.set("index", &0i64.to_variant());
    Some(shot)
}

fn passes(host: &mut Obj, spawn: &Obj) -> AnyArray {
    if FLIGHT.own(host) & 4 != 0 {
        return host.call("_passes_at_launch", &vslice![spawn]).to();
    }
    let Some(mut combat) = obj(host, "_combat").filter(|c| c.has_method("pass_through_sets"))
    else {
        return crate::any_dict::no_array();
    };
    let Some(mut shot) = shot(spawn) else {
        return crate::any_dict::no_array();
    };
    shot.set("origin", &spawn.get("origin"));
    crate::gs_combat::resolve::bullets::passes(&mut combat, &shot)
        .unwrap_or_else(|| combat.call("pass_through_sets", &vslice![shot]).to())
}
fn sticks(host: &mut Obj, spawn: &Obj) -> bool {
    if FLIGHT.own(host) & 8 != 0 {
        return host.call("_sticks", &vslice![spawn]).booleanize();
    }
    let key = StringName::from("sticks");
    if let Some(value) = spawn.get("meta").to::<VarDictionary>().get(&key) {
        return value.booleanize();
    }
    let Some(mut catalogue) = obj(host, "catalogue") else {
        return false;
    };
    crate::gs_weapon::inventory::catalogue_def(&mut catalogue, &spawn.get("id").to()).is_some_and(
        |def| {
            def.get("params")
                .to::<VarDictionary>()
                .get(&key)
                .is_some_and(|v| v.booleanize())
        },
    )
}
fn launch(host: &mut Obj, spawn: Obj, id: i64) -> Option<Obj> {
    if FLIGHT.own(host) & 2 != 0 {
        return host.call("launch", &vslice![spawn, id]).try_to().ok();
    }
    let mut class = host.get("_flight_class").try_to::<Obj>().ok()?;
    let mut flying = class.call("new", &[]).try_to::<Obj>().ok()?;
    let id = if id > 0 {
        id
    } else {
        let next = whole(host, "_next_id");
        host.set("_next_id", &(next + 1).to_variant());
        next
    };
    flying.set("id", &id.to_variant());
    flying.set("spawn", &spawn.to_variant());
    flying.set("position", &spawn.get("origin"));
    flying.set("velocity", &spawn.get("velocity"));
    flying.set("sticks", &sticks(host, &spawn).to_variant());
    flying.set("passes", &passes(host, &spawn).to_variant());
    host.get("_live").call("append", &vslice![flying]);
    host.emit_signal("launched", &vslice![flying]);
    Some(flying)
}
pub(crate) fn accept(host: &mut Obj, outcome: &Obj) -> bool {
    if !FLIGHT.extends(host) || FLIGHT.own(host) & 1 != 0 {
        return false;
    }
    for value in outcome.get("spawns").to::<AnyArray>().iter_shared() {
        if let Ok(spawn) = value.try_to::<Obj>() {
            launch(host, spawn, 0);
        }
    }
    true
}

pub(super) fn detonate(host: &mut Obj, flight: &Obj, at: Vector3) {
    if FLIGHT.own(host) & 16 != 0 {
        host.call("_detonate", &vslice![flight, at]);
        return;
    }
    let Some(spawn) = obj(flight, "spawn") else {
        return;
    };
    if let Some(mut combat) = obj(host, "_combat").filter(|c| flag(c, "is_authority"))
        && let Some(mut shot) = shot(&spawn)
    {
        let velocity = flight.get("velocity").to::<Vector3>();
        let direction = if velocity == Vector3::ZERO {
            Vector3::DOWN
        } else {
            velocity.normalized_or_zero()
        };
        shot.set("origin", &at.to_variant());
        shot.set("direction", &direction.to_variant());
        shot.set("damage", &0f64.to_variant());
        let kind = spawn.get("damage_type");
        shot.set("damage_type", &kind);
        shot.set("splash_type", &kind);
        shot.set("splash_radius", &spawn.get("splash_radius"));
        shot.set("splash_damage", &spawn.get("splash_damage"));
        shot.set("splash_hurts_owner", &true.to_variant());
        shot.set("max_range", &0f64.to_variant());
        shot.set("impacts", &Array::from(&[at][..]).to_variant());
        shot.set("pellets", &Array::from(&[direction][..]).to_variant());
        static COMBAT: Stock = Stock::new("gs_combat_manager.gd", &["resolve_shot"]);
        if COMBAT.extends(&combat)
            && COMBAT.own(&combat) == 0
            && let Ok(resolver) = combat
                .get("_shots")
                .try_to::<Gd<crate::gs_combat::resolve::GSSimCombatShots>>()
        {
            resolver.bind().resolve(combat, shot.clone(), -1.);
        } else {
            combat.call("resolve_shot", &vslice![shot]);
        }
        host.emit_signal("blasted", &vslice![at, spawn, shot]);
    }
    host.emit_signal("detonated", &vslice![at, spawn]);
}
#[godot_api(secondary)]
impl GSSimPhProjectiles {
    #[func(gd_self)]
    fn launch_one(this: Gd<Self>, spawn: Obj, id: i64) -> Option<Obj> {
        launch(&mut this.upcast(), spawn, id)
    }
    #[func(gd_self)]
    fn accept(this: Gd<Self>, outcome: Obj) {
        accept(&mut this.upcast(), &outcome);
    }
    #[func(gd_self)]
    fn detonate(this: Gd<Self>, flight: Obj, at: Vector3) {
        detonate(&mut this.upcast(), &flight, at);
    }
}
