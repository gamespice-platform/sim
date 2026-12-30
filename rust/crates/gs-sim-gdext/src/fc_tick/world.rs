//! Fatal Contact's shots and prop asks: a detonation and the queued asks.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{as_object, float, int, object, vec3};

/// Fatal Contact's world tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcWorld {}

#[godot_api]
impl GSSimFcWorld {
    /// A projectile goes off at `at`: the blast resolved, the cook's own harm, the launcher's throw, the signal.
    /// The scripts are GSShot, GSDamage and fc_rocket_jump.gd; `in_hand` is `FcGrenadeCook.IN_HAND_DAMAGE`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn detonate(
        &self,
        mut layer: Gd<Object>,
        flying: Gd<Object>,
        at: Vector3,
        mut shots: Gd<Object>,
        mut damages: Gd<Object>,
        mut rockets: Gd<Object>,
        in_hand: f64,
    ) {
        crate::calls::hit("GSSimFcWorld.detonate");
        let Some(spawn) = object(&flying, "spawn") else {
            return;
        };
        let combat = object(&layer, "_combat").filter(|c| c.get("is_authority").booleanize());
        if let Some(mut combat) = combat {
            let id = spawn.get("id");
            let owner = spawn.get("owner_entity");
            let tick = spawn.get("tick");
            let fuse = int(&spawn.get("fuse_ticks"));
            let def = object(&flying, "def");
            let rules = object(&layer, "rocket_rules");
            let Some(mut shot) =
                as_object(&shots.call("make", &[id, owner.clone(), tick.clone(), 0.to_variant()]))
            else {
                return;
            };
            let velocity = vec3(&flying.get("velocity"));
            let direction = if velocity != Vector3::ZERO {
                velocity.normalized()
            } else {
                Vector3::DOWN
            };
            let kind = spawn.get("damage_type");
            shot.set("origin", &at.to_variant());
            shot.set("direction", &direction.to_variant());
            shot.set("damage", &0.0.to_variant());
            shot.set("damage_type", &kind);
            shot.set("splash_type", &kind);
            // The Rocketjump's own blast hurts its shooter by `sv_rocket_jump_self_damage_scale` of the usual.
            if fuse <= 0
                && let Some(def) = def.as_ref()
                && let Some(rules) = rules.as_ref()
                && rockets
                    .call("is_rocketjump", &[def.to_variant()])
                    .booleanize()
            {
                let mut base = kind.clone();
                if base.is_nil() {
                    base = combat.call("damage_type", &[StringName::default().to_variant()]);
                }
                let scale =
                    rockets.call("self_damage_scale", &[def.to_variant(), rules.to_variant()]);
                let scaled = rockets.call("self_scaled_type", &[base, scale]);
                shot.set("splash_type", &scaled);
            }
            let splash = spawn.get("splash_damage");
            shot.set("splash_radius", &spawn.get("splash_radius"));
            shot.set("splash_damage", &splash);
            shot.set("splash_hurts_owner", &true.to_variant());
            shot.set("max_range", &0.0.to_variant());
            // The impact is where it landed: set by hand, the trace already happened. Both lists are typed, so the
            // shot's own are filled.
            shot.get("impacts").call("append", &[at.to_variant()]);
            shot.get("pellets")
                .call("append", &[direction.to_variant()]);
            // resolve_shot moves a far origin back to the attacker and traces again, which put every blast in the
            // owner's face: the believed origin is the blast for this one resolution.
            let origin_of = layer.get("origin_of").try_to::<Callable>();
            let eye = origin_of
                .ok()
                .filter(Callable::is_valid)
                .map(|f| f.call(std::slice::from_ref(&owner)))
                .filter(|eye| eye.get_type() == VariantType::VECTOR3);
            if eye.is_some() {
                combat.call(
                    "set_authoritative_origin",
                    &[owner.clone(), at.to_variant()],
                );
            }
            combat.call("resolve_shot", &[shot.to_variant()]);
            if let Some(eye) = eye {
                combat.call("set_authoritative_origin", &[owner.clone(), eye]);
            }
            // Cooked too long: the holder gets all of it, whatever falloff and armour would leave of the splash.
            if float(&splash) > 0.0
                && fuse <= 0
                && spawn
                    .get("meta")
                    .call("has", &["cooked_ticks".to_variant()])
                    .booleanize()
                && let Some(mut own) = as_object(&damages.call(
                    "make",
                    &[owner.clone(), owner.clone(), in_hand.to_variant(), kind],
                ))
            {
                own.set("tick", &tick);
                combat.call("apply_damage", &[own.to_variant()]);
            }
            // A launcher's missile throws its own shooter (`FcRocketJump` leaves be what it should not push).
            if fuse <= 0
                && let Some(def) = def
                && rules.is_some()
                && let Ok(launch) = layer.get("launch_owner").try_to::<Callable>()
                && launch.is_valid()
            {
                launch.call(&[owner, def.to_variant(), at.to_variant()]);
            }
        }
        layer.emit_signal("detonated", &[at.to_variant(), spawn.to_variant()]);
    }

    /// The prop asks clients sent since the last tick. `props` is fc_props.gd, whose `act` is the rule.
    #[func]
    fn answer_props(&self, mut props: Gd<Object>) {
        crate::calls::hit("GSSimFcWorld.answer_props");
        let Ok(queued) = props.get("_queued_acts").try_to::<AnyArray>() else {
            return;
        };
        if queued.is_empty() {
            return;
        }
        props.set("_queued_acts", &VarArray::new().to_variant());
        let Some(mut game) = object(&props, "game") else {
            return;
        };
        for entry in queued.iter_shared() {
            let id = int(&entry.call("get", &[0.to_variant()]));
            let Some(mut player) = as_object(&game.call("player_for", &[id.to_variant()])) else {
                continue;
            };
            if !player.call("is_alive", &[]).booleanize() {
                continue;
            }
            let muzzle = player.call("muzzle_position", &[]);
            props.call(
                "act",
                &[
                    id.to_variant(),
                    entry.call("get", &[1.to_variant()]),
                    muzzle,
                    entry.call("get", &[2.to_variant()]),
                ],
            );
        }
    }
}
