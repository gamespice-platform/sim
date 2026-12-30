//! `GSSimFcBullets`: a client's copies of the server's simulated bullets, flown for their tracers only, and which fitted
//! weapon fired a projectile.

use std::cell::Cell;

use godot::prelude::*;

use super::world_bits::is_script;
use super::{as_object, global, int, object, player};

/// From this gs-weapon build on a bullet world lets gs-sim fly the bullets that meet nothing.
const WORLD_BUILD: i64 = 95;
const WORLD: &str = "res://addons/gs_weapon/runtime/gs_weapon_bullet_world.gd";

fn made(class: &'static str, name: &str) -> Option<Gd<Object>> {
    let mut made = as_object(&global(class)?.call("new", &[]))?;
    made.set("name", &name.to_variant());
    Some(made)
}

/// The game holds it: the callables given to the bullets do not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcBullets {
    game: Cell<Option<InstanceId>>,
    base: Base<RefCounted>,
}

impl GSSimFcBullets {
    fn game(&self) -> Option<Gd<Object>> {
        Gd::try_from_instance_id(self.game.get()?).ok()
    }

    /// The game's `bullet_mirrors`, made with their cast, their ends and their world at the first bullet.
    fn copies(&self, game: &mut Gd<Object>) -> Option<Gd<Object>> {
        if let Some(there) = object(game, "bullet_mirrors") {
            return Some(there);
        }
        let mut bullets = made("GSWeaponBullets", "BulletMirrors")?;
        bullets.set("tick_rate", &game.get("tick_rate"));
        let me = self.to_gd();
        let cast = me.callable("cast").to_variant();
        bullets.set("cast_fn", &cast);
        let build = global("GSAddonApi")
            .map(|mut api| int(&api.call("build_level", &["gs_weapon".to_variant()])));
        if build.unwrap_or(0) >= WORLD_BUILD
            && let Some(mut world) = global(WORLD)
        {
            let world = world.call("new", &[]);
            bullets.call("use_world", &[world, cast]);
        }
        bullets.connect("expired", &me.callable("expired"));
        bullets.connect("hit", &me.callable("struck"));
        game.set("bullet_mirrors", &bullets.to_variant());
        game.call("add_child", &[bullets.to_variant()]);
        Some(bullets)
    }

    /// The game's tracers draw `bullets`.
    fn draw(game: &mut Gd<Object>, bullets: &Gd<Object>) {
        let follows = |tracers: &Gd<Object>| {
            bullets.is_connected("tracer", &Callable::from_object_method(tracers, "add"))
        };
        let tracers = object(game, "tracers");
        if tracers.as_ref().is_some_and(follows) {
            return;
        }
        let Some(mut tracers) = tracers.or_else(|| {
            let tracers = made("GSWeaponTracers", "Tracers")?;
            game.set("tracers", &tracers.to_variant());
            game.call("add_child", &[tracers.to_variant()]);
            Some(tracers)
        }) else {
            return;
        };
        tracers.call("follow", &[bullets.to_variant()]);
    }

    fn forget(&self, local: i64) {
        let Some(game) = self.game() else {
            return;
        };
        let ids = game.get("_mirror_ids");
        let Ok(all) = ids.try_to::<AnyDictionary>() else {
            return;
        };
        for server in all.keys_array().iter_shared() {
            if all.get(&server).is_some_and(|id| int(&id) == local) {
                ids.call("erase", &[server]);
            }
        }
    }
}

#[godot_api]
impl GSSimFcBullets {
    /// A bullet the server announced (BULLET) flies the same path here for a tracer. False when ballistics is off here,
    /// the weapon is unknown, or the copies are full.
    #[func]
    fn fly(
        &self,
        mut game: Gd<Object>,
        server_id: i64,
        weapon: StringName,
        origin: Vector3,
        velocity: Vector3,
        owner: i64,
    ) -> bool {
        crate::calls::hit("GSSimFcBullets.fly");
        self.game.set(Some(game.instance_id()));
        let rules = object(&game, "combat_feel")
            .and_then(|feel| object(&feel, "ballistics"))
            .filter(|rules| is_script(rules, "GSWeaponBallisticsRules"));
        let Some(rules) = rules else {
            return false;
        };
        if game.get("is_authority").booleanize()
            || object(&game, "combat").is_none()
            || velocity.length() < 0.001
        {
            return false;
        }
        let tuning = global("res://game/fc_player.gd")
            .and_then(|mut class| as_object(&class.call("weapon_catalogue", &[])))
            .filter(|all| all.clone().call("has", &[weapon.to_variant()]).booleanize())
            .and_then(|mut all| as_object(&all.call("get_def", &[weapon.to_variant()])))
            .and_then(|def| object(&def, "tuning"))
            .filter(|tuning| is_script(tuning, "GSWeaponBallistics"));
        let Some(tuning) = tuning else {
            return false;
        };
        let Some(mut bullets) = self.copies(&mut game) else {
            return false;
        };
        bullets.set("rules", &rules.to_variant());
        Self::draw(&mut game, &bullets);
        let args = [
            owner.to_variant(),
            origin.to_variant(),
            velocity.to_variant(),
            tuning.to_variant(),
        ];
        let id = int(&bullets.call("spawn", &args));
        if id > 0 {
            game.get("_mirror_ids")
                .call("set", &[server_id.to_variant(), id.to_variant()]);
        }
        id > 0
    }

    /// The server ended bullet `server_id` (BULLET_END).
    #[func]
    fn end(&self, game: Gd<Object>, server_id: i64) {
        crate::calls::hit("GSSimFcBullets.end");
        let ids = game.get("_mirror_ids");
        let key = server_id.to_variant();
        let local = ids.call("get", std::slice::from_ref(&key));
        if let Some(mut bullets) = object(&game, "bullet_mirrors")
            && !local.is_nil()
        {
            bullets.call("despawn", &[local]);
        }
        ids.call("erase", &[key]);
    }

    /// The bullets' `cast_fn`: `{position}` of the first thing between the two points but the shooter, or nothing.
    #[func]
    fn cast(&self, from: Vector3, to: Vector3, owner: i64) -> VarDictionary {
        crate::calls::hit("GSSimFcBullets.cast");
        let mut out = VarDictionary::new();
        let reach = to - from;
        let dist = f64::from(reach.length());
        let combat = self.game().and_then(|game| object(&game, "combat"));
        let (true, Some(mut combat)) = (dist > 0.0, combat) else {
            return out;
        };
        let Some(mut trace) = object(&combat, "trace") else {
            return out;
        };
        let shooter = as_object(&combat.call("hitboxes_of", &[owner.to_variant()]));
        let skip: VarArray = shooter.iter().map(|shooter| shooter.to_variant()).collect();
        trace.set("exclude", &skip.to_variant());
        let args = [
            from.to_variant(),
            (reach / dist as f32).to_variant(),
            dist.to_variant(),
            combat.call("hitbox_sets", &[]),
        ];
        if let Some(mut hit) = as_object(&trace.call("ray", &args))
            && hit.call("ok", &[]).booleanize()
        {
            out.set("position", &hit.get("point"));
        }
        out
    }

    #[func]
    fn expired(&self, id: i64) {
        crate::calls::hit("GSSimFcBullets.expired");
        self.forget(id);
    }

    /// The bullets' `hit`.
    #[func]
    fn struck(
        &self,
        id: i64,
        _owner: Variant,
        _info: Variant,
        _far: Variant,
        _mult: Variant,
        _b: Variant,
    ) {
        crate::calls::hit("GSSimFcBullets.struck");
        self.forget(id);
    }

    /// The fitted def that fired `spawn`: its owner's weapon in hand when it came from that, which tells the layer of a
    /// Rocketjump warhead.
    #[func]
    fn fired_def(&self, spawn: Gd<Object>, game: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcBullets.fired_def");
        let shooter = player(&game.get("_players"), int(&spawn.get("owner_entity")))?;
        let def = as_object(&object(&shooter, "arsenal")?.call("current_def", &[]))?;
        (def.get("id") == spawn.get("id")).then_some(def)
    }
}
