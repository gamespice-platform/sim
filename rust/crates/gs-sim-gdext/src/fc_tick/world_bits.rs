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
                    .unwrap_or_else(|_| crate::any_dict::no_array())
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
            .map_or(0.0, |t| t.get("speed").try_to_relaxed().unwrap_or(0.0))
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
                let shoots = path.ends_with(&behaviour.to_string()) || self.lead(&mut world, &def);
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

    fn lead(&self, world: &mut Gd<Object>, def: &Gd<Object>) -> bool {
        static LEAD: crate::stock::Stock =
            crate::stock::Stock::new("fc_bots_world_nav.gd", &["_make_lead", "_on_bullet_rules"]);
        let hooks = LEAD.own(world);
        if hooks & 1 != 0 {
            return world.call("_make_lead", vslice![*def]).booleanize();
        }
        let Some(tuning) = object(def, "tuning").filter(|t| is_script(t, "GSWeaponBallistics"))
        else {
            return false;
        };
        if super::float(&tuning.get("muzzle_velocity")) <= 0. {
            return false;
        }
        let Some(mut rules) = object(world, "game")
            .and_then(|game| object(&game, "combat_feel"))
            .and_then(|feel| object(&feel, "ballistics"))
        else {
            return false;
        };
        // A script's own answer to a rules change takes the place of `lead_rules`.
        let update = if hooks & 2 != 0 {
            world.callable("_on_bullet_rules")
        } else {
            self.to_gd()
                .callable("lead_rules")
                .bind(&[world.instance_id().to_i64().to_variant()])
        };
        if !rules.is_connected("changed", &update) {
            rules.connect("changed", &update);
        }
        let Some(mut class) = crate::fc_tick::global("GSWeaponBallistics") else {
            return false;
        };
        let made = class.call("new", &[]);
        world.get("_leads").call("set", &[def.to_variant(), made]);
        if hooks & 2 != 0 {
            world.call("_on_bullet_rules", &[]);
        } else {
            self.lead_rules(world.instance_id().to_i64());
        }
        true
    }

    #[func]
    fn lead_rules(&self, id: i64) {
        let Ok(world) = Gd::<Object>::try_from_instance_id(InstanceId::from_i64(id)) else {
            return;
        };
        let Some(rules) = object(&world, "game")
            .and_then(|game| object(&game, "combat_feel"))
            .and_then(|feel| object(&feel, "ballistics"))
        else {
            return;
        };
        let velocity = if rules.get("enabled").booleanize() {
            super::float(&rules.get("velocity"))
        } else {
            0.
        };
        let leads = world
            .get("_leads")
            .try_to::<AnyDictionary>()
            .unwrap_or_else(|_| crate::any_dict::no_dict());
        for (def, lead) in leads.iter_shared() {
            if let Some(tuning) = as_object(&def).and_then(|def| object(&def, "tuning"))
                && let Some(mut lead) = as_object(&lead)
            {
                let speed = super::float(&tuning.get("muzzle_velocity")) * velocity;
                lead.set("speed", &speed.to_variant());
            }
        }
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
        let at = super::who::muzzle(&mut body);
        let now = world_now(&mut world);
        let source = int(&body.get("player_id"));
        #[cfg(feature = "brain")]
        crate::gs_bot::world::emit(&mut world, at, loud, source, now);
        #[cfg(not(feature = "brain"))]
        world.call("emit_sound", vslice![at, loud, source, now]);
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn hit(
        &self,
        attacker: i64,
        victim: i64,
        _amount: f64,
        _point: Vector3,
        _headshot: bool,
        _lethal: bool,
        id: i64,
    ) {
        let Ok(mut world) = Gd::<Object>::try_from_instance_id(InstanceId::from_i64(id)) else {
            return;
        };
        let brains = world
            .get("brains")
            .try_to::<AnyDictionary>()
            .unwrap_or_else(|_| crate::any_dict::no_dict());
        let Some(mut brain) = brains.get(victim).and_then(|v| as_object(&v)) else {
            return;
        };
        if !brains.contains_key(attacker) {
            world.get("woken").call("set", vslice![victim, true]);
        }
        let contact = if super::bot_nav::FC_WORLD.keeps(&world, "contact")
            && let Ok(nav) = world
                .get("_ways")
                .try_to::<Gd<super::bot_nav::GSSimFcBotNav>>()
        {
            nav.bind().contact(world.clone(), attacker)
        } else {
            world.call("contact", vslice![attacker])
        };
        let now = world_now(&mut world);
        #[cfg(feature = "brain")]
        {
            let from =
                as_object(&contact).map_or(Vector3::INF, |mut c| crate::gs_bot::sync::eye(&mut c));
            crate::gs_bot::life::hurt(&mut brain, from, now);
        }
        #[cfg(not(feature = "brain"))]
        brain.call("hurt", vslice![Vector3::INF, now]);
    }
}

fn world_now(world: &mut Gd<Object>) -> f64 {
    if !super::bot_nav::FC_WORLD.keeps(world, "now") {
        return super::float(&world.call("now", &[]));
    }
    int(&world.get("_tick")).max(0) as f64 / super::float(&world.get("tick_rate"))
        + super::float(&world.get("clock_shift"))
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
