//! `GSSimZzDisasters`: Zombie Zone's side of the natural-disasters hooks, per tick and per player while one runs:
//! who is out in it, what a hurt does and what a push does.

use godot::classes::Script;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzDisasters {
    game: Option<Gd<Object>>,
    damage_script: Option<Gd<Script>>,
    dead: i64,
    by_hazard: Variant,
    ground: i64,
    air: i64,
}

fn object(v: Variant) -> Option<Gd<Object>> {
    v.try_to().ok()
}

#[godot_api]
impl GSSimZzDisasters {
    #[constant]
    const API: i64 = 1;

    /// `damage_script` is `GSDamage`, `dead` `ZzPlayer.Life.DEAD`, `by_hazard` the game's kill reason, `ground` and
    /// `air` the `GSFpsState.Mode` values.
    #[func]
    fn configure(
        &mut self,
        game: Gd<Object>,
        damage_script: Gd<Script>,
        dead: i64,
        by_hazard: Variant,
        ground: i64,
        air: i64,
    ) {
        crate::calls::hit("GSSimZzDisasters.configure");
        self.game = Some(game);
        self.damage_script = Some(damage_script);
        self.dead = dead;
        self.by_hazard = by_hazard;
        self.ground = ground;
        self.air = air;
    }

    /// The survivors still standing.
    #[func]
    fn players(&self) -> VarArray {
        crate::calls::hit("GSSimZzDisasters.players");
        let mut out = VarArray::new();
        let Some(mut game) = self.game.clone() else {
            return out;
        };
        let Ok(all) = game.call("survivors", &[]).try_to::<AnyArray>() else {
            return out;
        };
        for each in all.iter_shared() {
            let Some(player) = object(each.clone()) else {
                continue;
            };
            let life: i64 = player.get("life").try_to().unwrap_or_default();
            if life != self.dead
                && object(player.get("health")).is_none_or(|h| h.get("alive").booleanize())
            {
                out.push(&each);
            }
        }
        out
    }

    #[func]
    fn damage(&self, target: Gd<Object>, amount: f64, _at: Variant, event: Variant) {
        crate::calls::hit("GSSimZzDisasters.damage");
        let (Some(game), Some(mut script)) = (self.game.as_ref(), self.damage_script.clone())
        else {
            return;
        };
        let Some(mut combat) = object(game.get("combat")) else {
            return;
        };
        let id = target.get("entity_id");
        if id.is_nil() {
            return;
        }
        let kind = combat.call("damage_type", &[StringName::from("blast").to_variant()]);
        let Some(mut hit) =
            object(script.call("make", &[0i64.to_variant(), id, amount.to_variant(), kind]))
        else {
            return;
        };
        hit.set("tick", &game.get("_tick"));
        if let Some(event) = object(event) {
            let name = StringName::from(&event.get("kind").stringify());
            hit.set("weapon_id", &name.to_variant());
        }
        let mut context = VarDictionary::new();
        context.set("why", &self.by_hazard);
        hit.set("context", &context.to_variant());
        combat.call("apply_damage", &[hit.to_variant()]);
    }

    #[func]
    fn push(&self, player: Gd<Object>, dv: Vector3, _event: Variant) {
        crate::calls::hit("GSSimZzDisasters.push");
        let Some(controller) = object(player.get("controller")) else {
            return;
        };
        let pinned: i64 = player.get("pinned_by").try_to().unwrap_or_default();
        if pinned != 0 {
            return;
        }
        let Some(mut state) = object(controller.get("state")) else {
            return;
        };
        let velocity = state
            .get("velocity")
            .try_to::<Vector3>()
            .unwrap_or_default()
            + dv;
        state.set("velocity", &velocity.to_variant());
        let mode: i64 = state.get("mode").try_to().unwrap_or_default();
        if dv.y > 0.0
            && velocity.y > 1.0
            && mode == self.ground
            && let Some(mut motor) = object(controller.get("motor"))
        {
            motor.call("set_mode", &[state.to_variant(), self.air.to_variant()]);
        }
    }
}
