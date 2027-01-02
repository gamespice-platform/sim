//! Fatal Contact's map props and blast callbacks.
use super::{as_object, float, global, int, object, systems::GSSimFcSystems, who, world};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;

static MAP: Stock = Stock::new(
    "fc_map_props.gd",
    &[
        "_on_detonated",
        "_on_exploded",
        "_draw_blast",
        "_on_match_state",
        "reset",
    ],
);
static COMBAT: Stock = Stock::new("gs_combat_manager.gd", &["resolve_shot"]);

pub(super) fn prepare(props: &mut Obj, game: &Obj) {
    let missiles = object(game, "projectiles");
    if missiles != object(props, "_projectiles") {
        props.set("_projectiles", &missiles.to_variant());
        if let Some(mut missiles) = missiles {
            let told = if MAP.own(props) & 1 != 0 {
                props.callable("_on_detonated")
            } else if let Some(native) = object(props, "_native") {
                native.callable("map_detonated").bindv(&varray![&*props])
            } else {
                return;
            };
            if !missiles.is_connected("detonated", &told) {
                missiles.connect("detonated", &told);
            }
        }
    }
    if object(props, "_gather").is_none() {
        return;
    }
    let generation = who::roster_generation(game);
    if generation != int(&props.get("_roster_generation")) {
        let mut game = game.clone();
        let ids = who::ids(&mut game).to::<Array<i64>>();
        let players: VarArray = ids
            .iter_shared()
            .filter_map(|id| who::player_of(&mut game, id))
            .map(|p| p.to_variant())
            .collect();
        props.set("_players", &players.to_variant());
        props.set("_roster_generation", &generation.to_variant());
    }
    let players = props.get("_players").to::<VarArray>();
    let radii: Vec<f64> = players
        .iter_shared()
        .map(|v| {
            if as_object(&v).is_some_and(|mut p| who::living(&mut p)) {
                0.35
            } else {
                -1000.0
            }
        })
        .collect();
    props.set("_radii", &PackedFloat64Array::from(radii).to_variant());
}

fn spawn(game: &mut Obj, at: Vector3, amount: f64, radius: f64, by: i64) -> Option<Obj> {
    let mut class = global("GSWeaponSpawn")?;
    let mut spawn = as_object(&class.call("new", &[]))?;
    spawn.set("id", &StringName::from("barrel").to_variant());
    spawn.set("origin", &at.to_variant());
    spawn.set("splash_radius", &radius.to_variant());
    spawn.set("splash_damage", &amount.to_variant());
    spawn.set("owner_entity", &by.to_variant());
    spawn.set("tick", &who::tick(game).max(0).to_variant());
    Some(spawn)
}

fn explode(props: &Obj, at: Vector3, amount: f64, radius: f64, by: i64) {
    if object(props, "field").is_none_or(|field| !field.get("authoritative").booleanize()) {
        return;
    }
    let Some(mut game) = object(props, "game") else {
        return;
    };
    let Some(mut combat) = object(&game, "combat") else {
        return;
    };
    let owner = if by > 0 && who::player_of(&mut game, by).is_some_and(|mut p| who::living(&mut p))
    {
        by
    } else {
        0
    };
    let Some(mut spawn) = spawn(&mut game, at, amount, radius, owner) else {
        return;
    };
    let kind = crate::gs_combat::direct::kind(&mut combat, StringName::from("blast"));
    spawn.set("damage_type", &kind);
    let Some(mut class) = global("GSShot") else {
        return;
    };
    let Some(mut shot) = world::make_shot(
        &mut class,
        spawn.get("id"),
        owner.to_variant(),
        spawn.get("tick"),
    ) else {
        return;
    };
    shot.set("origin", &at.to_variant());
    shot.set("direction", &Vector3::DOWN.to_variant());
    shot.set("damage", &0.0f64.to_variant());
    shot.set("damage_type", &kind);
    shot.set("splash_type", &kind);
    shot.set("splash_radius", &radius.to_variant());
    shot.set("splash_damage", &amount.to_variant());
    shot.set("splash_hurts_owner", &true.to_variant());
    shot.set("max_range", &0.0f64.to_variant());
    shot.get("impacts").call("append", vslice![at]);
    shot.get("pellets").call("append", vslice![Vector3::DOWN]);
    let layer = object(&game, "projectiles");
    let eye = layer
        .as_ref()
        .filter(|_| owner > 0)
        .and_then(|p| world::origin(p, owner));
    if eye.is_some() {
        crate::gs_combat::set_origin(&mut combat, owner, at);
    }
    if COMBAT.own(&combat) != 0 {
        combat.call("resolve_shot", vslice![shot]);
    } else {
        crate::gs_combat::resolve::resolve_all(&combat, &varray![&shot]);
    }
    if let Some(eye) = eye {
        crate::gs_combat::set_origin(&mut combat, owner, eye);
    }
    if let Some(mut layer) = layer {
        layer.emit_signal("detonated", vslice![at, spawn]);
    }
}

#[godot_api(secondary)]
impl GSSimFcSystems {
    #[func(gd_self)]
    fn attach_map_props(this: Gd<Self>, props: Obj) {
        let (Some(mut field), Some(mut game)) = (object(&props, "field"), object(&props, "game"))
        else {
            return;
        };
        let bound = varray![&props];
        let own = MAP.own(&props);
        let exploded = if own & 2 != 0 {
            props.callable("_on_exploded")
        } else {
            this.callable("map_exploded").bindv(&bound)
        };
        field.connect("exploded", &exploded);
        let draw = if own & 4 != 0 {
            props.callable("_draw_blast")
        } else {
            this.callable("draw_blast").bindv(&bound)
        };
        field.set("draw_blast", &draw.to_variant());
        if field.get("authoritative").booleanize() {
            let reset = if own & 8 != 0 {
                props.callable("_on_match_state")
            } else {
                this.callable("map_match_state").bindv(&bound)
            };
            game.connect("match_state_changed", &reset);
        }
    }
    #[func]
    fn map_match_state(&self, _from: i64, to: i64, mut props: Obj) {
        if to != 3 {
            return;
        }
        if MAP.own(&props) & 16 != 0 {
            props.call("reset", &[]);
            return;
        }
        if let Some(mut field) = object(&props, "field") {
            #[cfg(feature = "prop_field")]
            crate::prop_field::transport::reset(&mut field);
            #[cfg(not(feature = "prop_field"))]
            field.call("reset", &[]);
            props.emit_signal("was_reset", &[]);
        }
    }
    #[func]
    fn map_detonated(&self, at: Vector3, spawn: Option<Obj>, props: Obj) {
        let (Some(spawn), Some(mut field)) = (spawn, object(&props, "field")) else {
            return;
        };
        let radius = float(&spawn.get("splash_radius"));
        let amount = float(&spawn.get("splash_damage"));
        if radius <= 0.0 || amount <= 0.0 {
            return;
        }
        let by = int(&spawn.get("owner_entity"));
        #[cfg(feature = "prop_field")]
        crate::prop_field::transport::blast(&mut field, at, radius, amount, 12.0, by);
        #[cfg(not(feature = "prop_field"))]
        field.call("blast", vslice![at, radius, amount, 12.0, by]);
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn map_exploded(
        &self,
        _id: i64,
        at: Vector3,
        amount: f64,
        radius: f64,
        _force: f64,
        by: i64,
        props: Obj,
    ) {
        explode(&props, at, amount, radius, by)
    }
    #[func]
    fn draw_blast(&self, at: Vector3, _radius: f64, props: Obj) {
        if object(&props, "field").is_some_and(|field| field.get("authoritative").booleanize()) {
            return;
        }
        let Some(mut game) = object(&props, "game") else {
            return;
        };
        if let Some(mut layer) = object(&game, "projectiles")
            && let Some(spawn) = spawn(&mut game, at, 0., 0., 0)
        {
            layer.emit_signal("detonated", vslice![at, spawn]);
        }
    }
}
