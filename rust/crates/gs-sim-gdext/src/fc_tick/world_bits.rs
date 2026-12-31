//! What Fatal Contact's bot world answers (fc_bots_world.gd): weapon classes, places to roam to, how fast a held
//! weapon's shot flies, and who is heard shooting.

// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::{as_object, int, object};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcWorldBits {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcWorldBits {
    /// gs-bot's class name for `def`: `styles` first, then its tags.
    #[func]
    fn class_of(&self, def: Gd<Object>, styles: AnyDictionary) -> StringName {
        crate::calls::hit("GSSimFcWorldBits.class_of");
        let id = def.get("id").stringify().to_string();
        let bare = StringName::from(id.strip_prefix("aw_").unwrap_or(&id));
        if let Some(known) = styles.get(&bare.to_variant()).filter(|k| !k.is_nil()) {
            return known.try_to().unwrap_or_default();
        }
        let tags = def.get("tags");
        let has = |tag: &str| {
            tags.call("has", &[StringName::from(tag).to_variant()])
                .booleanize()
        };
        StringName::from(if has("melee") {
            "melee"
        } else if has("scoped") {
            "sniper"
        } else if has("thrown") || has("grenade") {
            "throw"
        } else if has("automatic") {
            "rifle"
        } else {
            ""
        })
    }

    /// The first player's arsenal, for the weapon ratings.
    #[func]
    fn any_arsenal(&self, mut game: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcWorldBits.any_arsenal");
        let players = super::who::players(&mut game);
        let players = players.try_to::<AnyArray>().ok()?;
        let first = players.iter_shared().next()?;
        object(&as_object(&first)?, "arsenal")
    }

    /// The map's spawns and its surf landings; on a surf map spawns closer than `thinning` to one kept are one place.
    #[func]
    pub(super) fn places(&self, mut world: Gd<Object>, thinning: f64) -> PackedVector3Array {
        crate::calls::hit("GSSimFcWorldBits.places");
        let mut out: Vec<Vector3> = Vec::new();
        let spawns = object(&world, "game")
            .and_then(|game| object(&game, "map"))
            .and_then(|map| map.get("spawns").try_to::<AnyArray>().ok());
        let surf = as_object(&super::bot_world::pilot(&mut world));
        if let Some(spawns) = spawns {
            for spawn in spawns.iter_shared() {
                let Ok(at) = spawn.try_to::<Transform3D>().map(|t| t.origin) else {
                    continue;
                };
                if surf.is_some()
                    && out
                        .iter()
                        .any(|kept| (kept.distance_to(at) as f64) < thinning)
                {
                    continue;
                }
                out.push(at);
            }
        }
        let mut out = PackedVector3Array::from(out.as_slice());
        if let Some(mut surf) = surf {
            static SURF: crate::stock::Stock =
                crate::stock::Stock::new("fc_surf.gd", &["landing_points"]);
            if SURF.extends(&surf) && SURF.own(&surf) == 0 {
                for edge in surf
                    .get("edges")
                    .try_to::<AnyArray>()
                    .unwrap_or_default()
                    .iter_shared()
                    .filter_map(|v| as_object(&v))
                {
                    if edge.get("linked").booleanize()
                        && let Ok(pos) = edge.get("to").try_to::<Vector3>()
                    {
                        out.push(pos);
                    }
                }
                let points = crate::any_dict::element(&surf.get("teleports"));
                for (id, _) in crate::any_dict::element(&surf.get("_pads")).iter_shared() {
                    if let Some(pair) = points.get(&id)
                        && let Ok(pair) = pair.try_to::<AnyArray>()
                        && let Some(at) = pair.get(0).and_then(|v| v.try_to::<Vector3>().ok())
                    {
                        out.push(at);
                    }
                }
            } else if let Ok(points) = surf
                .call("landing_points", &[])
                .try_to::<PackedVector3Array>()
            {
                out.extend_array(&points);
            }
        }
        out
    }

    /// How fast the shot `p` holds flies, m/s; 0 for hitscan, a swing or a throw.
    #[func]
    fn speed_of(&self, world: Gd<Object>, p: Option<Gd<Object>>, behaviour: GString) -> f64 {
        crate::calls::hit("GSSimFcWorldBits.speed_of");
        as_object(&self.tuning_of(world, p, behaviour))
            .map_or(0.0, |t| t.get("speed").try_to().unwrap_or(0.0))
    }

    /// [method speed_of] the contact `shooter`.
    #[func]
    pub(super) fn projectile_speed(
        &self,
        world: Gd<Object>,
        shooter: Option<Gd<Object>>,
        behaviour: GString,
    ) -> f64 {
        crate::calls::hit("GSSimFcWorldBits.projectile_speed");
        let p = shooter.and_then(|s| {
            let players = world.get("_players").try_to::<AnyDictionary>().ok()?;
            as_object(&players.get(int(&s.get("id")))?)
        });
        self.speed_of(world, p, behaviour)
    }

    /// `p`'s held weapon's ballistics when what it shoots takes time to arrive, else null.
    #[func]
    fn tuning_of(
        &self,
        mut world: Gd<Object>,
        p: Option<Gd<Object>>,
        behaviour: GString,
    ) -> Variant {
        crate::calls::hit("GSSimFcWorldBits.tuning_of");
        let Some(arsenal) = p.and_then(|p| object(&p, "arsenal")) else {
            return Variant::nil();
        };
        let Some(def) = as_object(&crate::held_slot::current_def(&arsenal)) else {
            return Variant::nil();
        };
        let Ok(known) = world.get("_projectile_def").try_to::<AnyDictionary>() else {
            return Variant::nil();
        };
        let key = def.to_variant();
        let shoots = match known.get(&key) {
            Some(v) => v.booleanize(),
            None => {
                let path = def.get("behaviour_path").stringify().to_string();
                let shoots = path.ends_with(&behaviour.to_string())
                    || world
                        .call("_make_lead", std::slice::from_ref(&key))
                        .booleanize();
                // The world's own dictionary, written through a call so its types are kept.
                world
                    .get("_projectile_def")
                    .call("get_or_add", &[key.clone(), shoots.to_variant()]);
                shoots
            }
        };
        let tuning = def.get("tuning");
        if !shoots || !as_object(&tuning).is_some_and(|t| is_script(&t, "GSWeaponBallistics")) {
            return Variant::nil();
        }
        world.get("_leads").call("get", &[key, tuning])
    }

    /// Listens for `p`'s uses once, each one a sound in `world`.
    #[func]
    fn hear_player(&self, world: Gd<Object>, p: Option<Gd<Object>>) {
        crate::calls::hit("GSSimFcWorldBits.hear_player");
        let Some(mut body) = p.filter(|p| p.has_signal("used")) else {
            return;
        };
        if body.has_meta("fc_bot_heard") || object(&body, "arsenal").is_none() {
            return;
        }
        body.set_meta("fc_bot_heard", &true.to_variant());
        let heard = self
            .to_gd()
            .callable("heard")
            .bind(&[world.instance_id().to_i64().to_variant(), body.to_variant()]);
        body.connect("used", &heard);
    }

    /// Every shot is a sound; a swing or a throw is a quieter one.
    #[func]
    fn heard(&self, outcome: Option<Gd<Object>>, world: i64, mut body: Gd<Object>) {
        crate::calls::hit("GSSimFcWorldBits.heard");
        let Some(outcome) = outcome.filter(|o| o.get("used").booleanize()) else {
            return;
        };
        let Ok(mut world) = Gd::<Object>::try_from_instance_id(InstanceId::from_i64(world)) else {
            return;
        };
        let empty = |name: &str| outcome.get(name).call("is_empty", &[]).booleanize();
        let loud: f64 = if !empty("shots") || !empty("spawns") {
            1.0
        } else {
            0.3
        };
        let at = super::who::muzzle(&mut body).to_variant();
        let now = world.call("now", &[]);
        world.call(
            "emit_sound",
            &[at, loud.to_variant(), body.get("player_id"), now],
        );
    }
}

/// Whether `of`'s script is `class` or extends it.
pub(super) fn is_script(of: &Gd<Object>, class: &str) -> bool {
    let mut at = of.get_script();
    while let Some(script) = at {
        if script.get_global_name() == class {
            return true;
        }
        at = script.get_base_script();
    }
    false
}
