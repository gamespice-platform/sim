//! Fatal Contact's shots and prop asks: a detonation and the queued asks.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{as_object, float, int, object, rocket_jump, vec3};
use crate::flights::GSSimFlights;
use crate::port_arena_weapons::rocket_jump::is_rocketjump;
use crate::shots::GSSimShots;

pub(super) fn make_shot(
    shots: &mut Gd<Object>,
    weapon: Variant,
    owner: Variant,
    tick: Variant,
) -> Option<Gd<Object>> {
    let mut shot = as_object(&shots.call("new", &[]))?;
    shot.set("weapon_id", &weapon);
    shot.set("attacker", &owner);
    shot.set("tick", &tick);
    shot.set("index", &0i64.to_variant());
    Some(shot)
}

/// A game's own origin callback takes precedence. Stock throwers have their
/// muzzle read from the same player as the tick that launched the projectile.
pub(super) fn origin(layer: &Gd<Object>, id: i64) -> Option<Vector3> {
    if let Ok(hook) = layer.get("origin_of").try_to::<Callable>()
        && hook.is_valid()
    {
        return hook.call(vslice![id]).try_to().ok();
    }
    let mut game = object(layer, "_origin_game")?;
    let mut player = super::who::player_of(&mut game, id)?;
    Some(super::who::muzzle(&mut player))
}

/// Prop asks answered for one player in one tick; each traces the physics space. The rest are dropped.
const PROP_ACTS_A_TICK: usize = 4;

/// Whether `id` may have one more ask answered this tick, counting it when so.
fn take_prop_act(answered: &mut Vec<i64>, id: i64) -> bool {
    let room = answered.iter().filter(|&&other| other == id).count() < PROP_ACTS_A_TICK;
    if room {
        answered.push(id);
    }
    room
}

/// A fused grenade's bounce without `sv_grenade_*` rules: the speed kept into the surface and along it, the speed it stops
/// below on a floor, and the bounces it stops after. Low into it (rubber otherwise), higher along it (it rolls on).
const PLAIN_BOUNCE: (f64, f64, f64, i64) = (0.35, 0.7, 1.2, 12);

/// Fatal Contact's world tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcWorld {}

#[godot_api]
impl GSSimFcWorld {
    /// A projectile goes off at `at`: the blast resolved, the cook's own harm, the launcher's throw, the signal.
    /// The scripts are GSShot and GSDamage; `in_hand` is `FcGrenadeCook.IN_HAND_DAMAGE`.
    #[func]
    fn detonate(
        &self,
        mut layer: Gd<Object>,
        flying: Gd<Object>,
        at: Vector3,
        mut shots: Gd<Object>,
        mut damages: Gd<Object>,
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
            let Some(mut shot) = make_shot(&mut shots, id, owner.clone(), tick.clone()) else {
                return;
            };
            let velocity = super::launch::velocity(&flying);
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
                && is_rocketjump(def)
            {
                let mut base = kind.clone();
                if base.is_nil() {
                    base = combat.call("damage_type", &[StringName::default().to_variant()]);
                }
                if let Some(scaled) = rocket_jump::own_type(def, rules, &base) {
                    shot.set("splash_type", &scaled);
                }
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
            let eye = origin(&layer, int(&owner)).map(|at| at.to_variant());
            if eye.is_some() {
                crate::gs_combat::set_origin(&mut combat, int(&owner), at);
            }
            crate::gs_combat::resolve::resolve_all(&combat, &varray![&shot]);
            if let Some(eye) = eye {
                crate::gs_combat::set_origin(&mut combat, int(&owner), vec3(&eye));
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
                crate::gs_combat::direct::apply(&mut combat, own);
            }
            // A launcher's missile throws its own shooter (`rocket_jump` leaves be what it should not push).
            if fuse <= 0
                && let Some(def) = def
                && let Some(rules) = rules
                && let Some(mut game) = object(&layer, "_origin_game")
                && let Some(player) = super::who::player_of(&mut game, int(&owner))
            {
                let _pushed = rocket_jump::throw(&player, &def, &rules, at);
            }
        }
        layer.emit_signal("detonated", &[at.to_variant(), spawn.to_variant()]);
    }

    /// Throws `player` off their own blast at `at` by `def`'s and `rules`' numbers. Returns whether it pushed.
    #[func]
    fn throw_owner(
        &self,
        player: Gd<Object>,
        def: Gd<Object>,
        rules: Gd<Object>,
        at: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimFcWorld.throw_owner");
        rocket_jump::throw(&player, &def, &rules, at).unwrap_or(false)
    }

    /// Everything a tick of weapon use produced. `made` is fc_projectiles.gd's `Flying`.
    #[func]
    fn accept(&self, mut layer: Gd<Object>, outcome: Gd<Object>, mut made: Gd<Object>) {
        crate::calls::hit("GSSimFcWorld.accept");
        let Ok(spawns) = outcome.get("spawns").try_to::<AnyArray>() else {
            return;
        };
        for spawn in spawns.iter_shared() {
            if let Some(mut spawn) = as_object(&spawn)
                && let Some(mut flying) = as_object(&made.call("new", &[]))
            {
                super::launch::launch(&mut layer, &mut spawn, &mut flying);
            }
        }
    }

    /// Launches `spawn` as `flying`, a new `Flying` of fc_projectiles.gd.
    #[func]
    fn launch(&self, mut layer: Gd<Object>, mut spawn: Gd<Object>, mut flying: Gd<Object>) {
        crate::calls::hit("GSSimFcWorld.launch");
        super::launch::launch(&mut layer, &mut spawn, &mut flying);
    }

    /// Takes `flying` back from the flight rows, as far as it has flown.
    #[func]
    fn leave(&self, mut flying: Gd<Object>) {
        crate::calls::hit("GSSimFcWorld.leave");
        super::launch::leave(&mut flying);
    }

    /// Flies every projectile of `layer` (fc_projectiles.gd) one tick and sets off the ones that are due, last launched
    /// first. They have all moved before the first goes off; one that ended the round cleared the list.
    #[func]
    pub(super) fn fly(&self, mut layer: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcWorld.fly");
        let Ok(live) = layer.get("_live").try_to::<AnyArray>() else {
            return;
        };
        let (Some(mut rows), Ok(bounds)) = (
            object(&layer, "_rows"),
            layer.get("_bounds").try_to::<Gd<GSSimShots>>(),
        ) else {
            return;
        };
        let Ok(mut flights) = rows.get("native").try_to::<Gd<GSSimFlights>>() else {
            return;
        };
        let combat = object(&layer, "_combat");
        let mut posing = bounds.clone();
        let posed = posing.bind_mut().pose_manager(combat.clone());
        let mut damp = 1.0;
        let rules =
            object(&layer, "grenade_rules").filter(|_| layer.get("_rules_bounce").booleanize());
        if let Some(rules) = rules {
            flights.bind_mut().set_bounce(
                float(&rules.get("bounce")),
                float(&rules.get("friction")),
                float(&rules.get("rest_speed")),
                float(&rules.get("max_bounces")) as i64,
            );
            let damping = float(&rules.get("damping"));
            if damping > 0.0 {
                damp = (-damping * delta).exp();
            }
        } else {
            let (bounce, friction, rest_speed, max_bounces) = PLAIN_BOUNCE;
            flights
                .bind_mut()
                .set_bounce(bounce, friction, rest_speed, max_bounces);
        }
        let trace = combat.and_then(|c| object(&c, "trace"));
        // `_blocked` asks this one: a trace with a script of its own (a map's or a mod's).
        rows.set("_trace", &trace.to_variant());
        let acts = GSSimFlights::fly(
            flights.clone(),
            delta,
            float(&layer.get("_gravity")),
            damp,
            posed.then_some(bounds),
            trace,
            rows.get("_blocked_fn")
                .try_to()
                .unwrap_or_else(|_| Callable::invalid()),
        );
        rows.set("_trace", &Variant::nil());
        for act in acts.as_slice().as_chunks::<2>().0 {
            let Some(flying) = usize::try_from(act[0]).ok().and_then(|at| live.get(at)) else {
                return;
            };
            if let Some(mut body) = as_object(&flying) {
                let at = super::launch::position(&body);
                detonate(&layer, &body, at);
                super::launch::leave(&mut body);
            }
            live.to_variant().call("erase", &[flying]);
        }
    }

    /// The prop asks clients sent since the last tick. `props` is fc_props.gd, whose `act` is the rule.
    #[func]
    pub(super) fn answer_props(&self, mut props: Gd<Object>) {
        crate::calls::hit("GSSimFcWorld.answer_props");
        let Ok(queued) = props.get("_queued_acts").try_to::<AnyArray>() else {
            return;
        };
        if queued.is_empty() {
            return;
        }
        props.set("_queued_acts", &VarArray::new().to_variant());
        let Some(game) = object(&props, "game") else {
            return;
        };
        let mut answered = Vec::new();
        for entry in queued.iter_shared() {
            let id = int(&entry.call("get", &[0.to_variant()]));
            if !take_prop_act(&mut answered, id) {
                continue;
            }
            let Some(mut player) = super::player(&game.get("_players"), id) else {
                continue;
            };
            if !super::alive(&player) {
                continue;
            }
            let muzzle = super::who::muzzle(&mut player).to_variant();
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

pub(super) fn detonate(layer: &Gd<Object>, body: &Gd<Object>, at: Vector3) {
    static PROJECTILES: crate::stock::Stock =
        crate::stock::Stock::new("fc_projectiles.gd", &["_detonate"]);
    if !PROJECTILES.extends(layer) || PROJECTILES.own(layer) != 0 {
        layer
            .clone()
            .call("_detonate", &[body.to_variant(), at.to_variant()]);
        return;
    }
    let Some(world) =
        object(layer, "_world").and_then(|world| world.try_cast::<GSSimFcWorld>().ok())
    else {
        return;
    };
    let (Some(shots), Some(damages), Some(cook)) = (
        super::global("GSShot"),
        super::global("GSDamage"),
        object(layer, "FcGrenadeCook"),
    ) else {
        return;
    };
    world.bind().detonate(
        layer.clone(),
        body.clone(),
        at,
        shots,
        damages,
        float(&cook.get("IN_HAND_DAMAGE")),
    );
}

#[cfg(test)]
mod tests {
    use super::{PROP_ACTS_A_TICK, take_prop_act};

    #[test]
    fn one_player_cannot_fill_a_tick_with_prop_acts() {
        let mut answered = Vec::new();
        let taken = (0..100).filter(|_| take_prop_act(&mut answered, 7)).count();
        assert_eq!(taken, PROP_ACTS_A_TICK);
        assert!(take_prop_act(&mut answered, 8));
    }
}
