//! Game rules attached to stock drops by Fatal Contact and Zombie Zone.
use super::{GSSimWeaponTicks, Obj};
use godot::prelude::*;

#[cfg(feature = "motor")]
use crate::fc_tick::who;
#[cfg(feature = "motor")]
use crate::gs_weapon::inventory;

/// A weapon taken off the floor is selected only if the taker still owns it.
/// An ammo-only pickup can also leave its source on the ground.
#[cfg(feature = "motor")]
fn to_hand(game: &mut Obj, id: i64, weapon: &StringName) {
    if id == 0 {
        return;
    }
    let Some(mut arsenal) =
        who::player_of(game, id).and_then(|player| player.get("arsenal").try_to::<Obj>().ok())
    else {
        return;
    };
    if inventory::carries(&mut arsenal, weapon)
        && let Some(definition) = inventory::definition(&arsenal, weapon)
    {
        inventory::bring_to_hand(&mut arsenal, definition.get("slot").to());
    }
}

#[godot_api(secondary)]
impl GSSimWeaponTicks {
    #[cfg(feature = "motor")]
    #[func]
    fn wire_fc(mut layer: Obj, game: Obj, looked: VarDictionary) {
        let Ok(ticks) = layer.get("_ticks").try_to::<Gd<Self>>() else {
            return;
        };
        let team = ticks.callable("fc_team").bindv(&varray![&game]);
        let velocity = ticks.callable("fc_velocity").bindv(&varray![&game]);
        let look = ticks.callable("fc_look_of").bindv(&varray![&looked]);
        layer.set("team_of", &team.to_variant());
        layer.set("velocity_of", &velocity.to_variant());
        layer.set("look_of", &look.to_variant());

        // The removal signal names just a drop, whereas a partial pickup still
        // has the state on the floor. Keep the ids local to this layer.
        let lying = VarDictionary::new();
        let remember = ticks.callable("fc_dropped").bindv(&varray![&lying]);
        let taken = ticks.callable("fc_removed").bindv(&varray![&game, &lying]);
        let ammo = ticks.callable("fc_ammo").bindv(&varray![&game, &layer]);
        layer.connect("dropped", &remember);
        layer.connect("removed", &taken);
        layer.connect("ammo_changed", &ammo);
    }

    #[cfg(feature = "motor")]
    #[func]
    fn fc_team(&self, id: i64, mut game: Obj) -> i64 {
        if who::has_sides(&mut game) {
            who::side(&mut game, id)
        } else {
            0
        }
    }

    #[cfg(feature = "motor")]
    #[func]
    fn fc_velocity(&self, id: i64, mut game: Obj) -> Vector3 {
        who::player_of(&mut game, id)
            .and_then(|player| player.get("controller").try_to::<Obj>().ok())
            .and_then(|controller| controller.get("state").try_to::<Obj>().ok())
            .map_or(Vector3::ZERO, |state| state.get("velocity").to())
    }

    #[cfg(feature = "motor")]
    #[func]
    fn fc_dropped(
        &self,
        id: i64,
        state: VarDictionary,
        _at: Transform3D,
        _velocity: Vector3,
        _owner: i64,
        mut lying: VarDictionary,
    ) {
        lying.set(id, &StringName::from(&state.at("id").stringify()));
    }

    #[cfg(feature = "motor")]
    #[func]
    fn fc_removed(&self, drop_id: i64, id: i64, mut game: Obj, mut lying: VarDictionary) {
        let taken = id != 0 && game.get("is_authority").booleanize();
        if taken {
            let weapon = lying
                .get(drop_id)
                .map_or_else(StringName::default, |v| v.to());
            to_hand(&mut game, id, &weapon);
        }
        lying.remove(drop_id);
        if taken {
            let mut picked = game.get("gungame_picked");
            picked.call("set", vslice![id, true]);
            let mut counts = game.get("weapon_takes");
            let count = counts.call("get", vslice![id, 0i64]).to::<i64>();
            counts.call("set", vslice![id, count + 1]);
        }
    }

    #[cfg(feature = "motor")]
    #[func]
    fn fc_ammo(&self, _drop_id: i64, state: VarDictionary, mut game: Obj, layer: Obj) {
        if layer.has_meta("fc_drop_user") {
            let id = layer.get_meta("fc_drop_user").to::<i64>();
            to_hand(
                &mut game,
                id,
                &StringName::from(&state.at("id").stringify()),
            );
        }
    }

    #[cfg(feature = "motor")]
    #[func]
    fn fc_look_of(&self, id: StringName, looked: VarDictionary) -> Option<Gd<Node3D>> {
        Self::fc_look(id, false, looked)
    }

    #[func]
    fn fc_look(id: StringName, now: bool, mut looked: VarDictionary) -> Option<Gd<Node3D>> {
        use godot::classes::Script;
        let mut table =
            godot::tools::try_load::<Script>("res://addons/fc_weapons/art/aw_weapon_art_table.gd")
                .ok()?;
        let mut rows = table.get("_table").to::<VarDictionary>();
        if rows.is_empty() || table.get("_built_pending").booleanize() {
            rows = table.call("table", &[]).to();
        }
        let art = rows.get(&id)?.try_to::<Obj>().ok()?;
        let mut script =
            godot::tools::try_load::<Script>("res://addons/fc_weapons/view/aw_world_model.gd")
                .ok()?;
        let mut model = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
        model.set("wall_response", &false.to_variant());
        model.set("cast_shadow", &false.to_variant());
        let budget = script.get("equip_budget_usec");
        if now || !looked.contains_key(&id) {
            script.set("equip_budget_usec", &0i64.to_variant());
            looked.set(&id, true);
        }
        #[cfg(feature = "world_hold")]
        crate::gs_weapon::aw_build::equip(&mut model.clone().upcast(), Some(art));
        #[cfg(not(feature = "world_hold"))]
        model.call("equip", vslice![art]);
        script.set("equip_budget_usec", &budget);
        Some(model)
    }

    #[cfg(feature = "zombie")]
    #[func]
    fn zz_look(id: StringName, weapons: Gd<godot::classes::Script>) -> Option<Gd<Node3D>> {
        let id = crate::zz_hands::resolve(&weapons, id);
        let art = crate::gs_weapon::zee::table()?
            .get(&id)?
            .try_to::<Obj>()
            .ok()?;
        let mut script = godot::tools::try_load::<godot::classes::Script>(
            "res://addons/zee_weapons/view/zee_world_model.gd",
        )
        .ok()?;
        let mut model = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
        #[cfg(feature = "world_hold")]
        crate::gs_weapon::hand_model::zee_world(&mut model.clone().upcast(), Some(art));
        #[cfg(not(feature = "world_hold"))]
        model.call("equip", vslice![art]);
        Some(model)
    }
}
