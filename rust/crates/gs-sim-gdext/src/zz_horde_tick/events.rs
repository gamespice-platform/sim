//! The combat and spawner signals arrive in the middle of an attack. By the
//! time the next pellet lands the dead NPC's combat indexes have gone.
use super::{GSSimZzHordeTick, Obj, dict, int, npc, num, obj, zz_asks};
use crate::any_dict::AnySet as _;
use crate::{
    crowd::GSSimCrowdGrid, stock::Stock, threat::GSSimBotThreat, zz::deaths, zz_tick::GSSimZzTick,
};
use godot::classes::Node;
use godot::prelude::*;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &["decide_death", "_release_maker_child", "_forget_combat"],
);
static BODY: Stock = Stock::new("zz_zombie_body.gd", &["set_flag"]);
static GAME: Stock = Stock::new("zz_game.gd", &["key_for_entity"]);
static HAZARDS: Stock = Stock::new("zz_hazards.gd", &["ignite"]);

fn attacker(game: &mut Obj, damage: &Obj) -> StringName {
    let id = int(damage, "attacker");
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.call("key_for_entity", vslice![id]).to();
    }
    zz_asks::player_for_entity(game, id)
        .map_or_else(StringName::default, |p| p.get("player_id").to())
}

fn member(horde: &Obj, id: i64) -> Option<Obj> {
    if id / 1_000_000_000_000 != 2 {
        return None;
    }
    dict(horde, "_by_entity").get(id)?.try_to().ok()
}

fn release(horde: &mut Obj, npc: &Obj) {
    if HORDE.own(horde) & 2 != 0 {
        horde.call("_release_maker_child", vslice![*npc]);
        return;
    }
    if let Some(maker) = dict(horde, "_maker_of").remove(int(npc, "instance_id")) {
        horde.emit_signal("maker_child_gone", vslice![maker]);
    }
}

fn health(node: &Obj) -> Option<Obj> {
    node.clone()
        .try_cast::<Node>()
        .ok()?
        .get_node_or_null("Health")
        .map(|n| n.upcast())
}

fn ignite(game: &Obj, npc: &Obj, damage: &Obj) {
    let Some(mut hazards) = obj(game, "hazards") else {
        return;
    };
    if !deaths::weapon(game, &damage.get("weapon_id")).is_some_and(|d| {
        d.get("tags")
            .to::<Array<StringName>>()
            .contains(&StringName::from("incendiary"))
    }) {
        return;
    }
    if !HAZARDS.extends(&hazards) || HAZARDS.own(&hazards) != 0 {
        hazards.call("ignite", vslice![*npc]);
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    if !npc::is_alive(npc) {
        return;
    }
    let mut burning = dict(&hazards, "_burning");
    let id = int(npc, "instance_id");
    let until = zz_asks::now(game) + num(&config, "hazard_afterburn_seconds");
    let before = burning.get(id).map_or(0., |v| crate::game_frame::float(&v));
    burning.set(id, before.max(until));
}

fn forget(horde: &mut Obj, npc: &Obj) {
    if HORDE.own(horde) & 4 != 0 {
        horde.call("_forget_combat", vslice![*npc]);
        return;
    }
    let Some(game) = obj(horde, "game") else {
        return;
    };
    let id = zz_asks::npc_id(&game, horde, npc);
    if id == 0 {
        return;
    }
    if let Some(mut combat) = obj(&game, "combat") {
        crate::gs_combat::direct::forget(&mut combat, id);
    }
    if let Some(mut table) = obj(&game, "entities") {
        crate::gs_entity::close(&mut table, id, "killed".into());
    }
    dict(horde, "_by_entity").remove(id);
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func(gd_self)]
    fn bind_combat(this: Gd<Self>, horde: Obj, mut spawner: Obj, mut combat: Obj) {
        let args = varray![&horde];
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think",
            feature = "volumes"
        ))]
        spawner.connect("spawned", &this.callable("spawned").bindv(&args));
        spawner.connect("removed", &this.callable("removed").bindv(&args));
        spawner.connect("died", &this.callable("died").bindv(&args));
        combat.connect("entity_killed", &this.callable("killed").bindv(&args));
        combat.connect("damage_applied", &this.callable("damaged").bindv(&args));
    }

    #[func]
    fn removed(&self, npc: Obj, _reason: StringName, mut horde: Obj) {
        if let Ok(mut threat) = horde.get("threat_native").try_to::<Gd<GSSimBotThreat>>() {
            threat.bind_mut().forget(int(&npc, "instance_id"));
        }
        release(&mut horde, &npc);
        horde.emit_signal("zombie_removed", vslice![npc]);
        forget(&mut horde, &npc);
    }

    #[func]
    fn died(&self, npc: Obj, by: StringName, mut horde: Obj) {
        release(&mut horde, &npc);
        if let Ok(mut crowd) = horde.get("crowd").try_to::<Gd<GSSimCrowdGrid>>() {
            let index = crowd.bind().index_of(int(&npc, "instance_id"));
            crowd.bind_mut().forget(index);
        }
        let mut node = obj(&npc, "node");
        let fatal = node
            .as_ref()
            .and_then(health)
            .and_then(|health| obj(&health, "last_fatal"));
        if let Some(body) = node.as_mut().filter(|node| BODY.extends(node)) {
            let choice = if HORDE.own(&horde) & 1 != 0 {
                horde.call("decide_death", vslice![npc, fatal])
            } else {
                GSSimZzTick::zombie_reaction(horde.clone(), npc.clone(), fatal.clone())
            };
            body.set("death", &choice);
        }
        horde.emit_signal("zombie_died", vslice![npc, by, fatal]);
    }

    #[func]
    fn killed(&self, id: i64, damage: Obj, horde: Obj) {
        let (Some(npc), Some(mut game), Some(mut spawner)) = (
            member(&horde, id),
            obj(&horde, "game"),
            obj(&horde, "spawner"),
        ) else {
            return;
        };
        let by = attacker(&mut game, &damage);
        crate::gs_npc::events::report(&mut spawner, int(&npc, "instance_id"), by);
    }

    #[func]
    fn damaged(&self, damage: Obj, horde: Obj) {
        let lost = num(&damage, "health_lost");
        if lost <= 0. {
            return;
        }
        let Some(mut npc) = member(&horde, int(&damage, "victim")).filter(npc::is_alive) else {
            return;
        };
        let (Some(mut game), Some(spawner)) = (obj(&horde, "game"), obj(&horde, "spawner")) else {
            return;
        };
        if let Some(mut node) = obj(&npc, "node")
            && let Some(health) = health(&node)
        {
            let value = health.get("health");
            npc.set("health", &value);
            if BODY.extends(&node) {
                node.set("health", &value);
            }
        }
        let by = attacker(&mut game, &damage);
        npc.set("engaged_at", &spawner.get("_now"));
        if let Some(mut brain) = obj(&npc, "brain") {
            crate::gs_npc_ai::events::damaged(&mut brain, lost, &by);
        }
        ignite(&game, &npc, &damage);
        if num(&damage, "amount") >= 24.
            && num(&damage, "distance") < 5.
            && obj(&npc, "def").is_some_and(|d| d.get("id").to_string() == "common")
            && let Some(mut brain) = obj(&npc, "brain")
            && brain.has_method("stagger")
        {
            let direction = damage.get("direction").to::<Vector3>();
            #[cfg(all(feature = "brain", feature = "crowd", feature = "threat"))]
            if crate::zz::pack_brain::stagger_stock(&mut brain, direction, 0.35, 3.0) {
                return;
            }
            brain.call("stagger", vslice![direction, 0.35, 3.0]);
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn open_zombie(game: Obj, npc: Obj) -> i64 {
        let (Some(mut table), Some(node)) = (obj(&game, "entities"), obj(&npc, "node")) else {
            return 0;
        };
        crate::gs_entity::open_npc(&mut table, &node, zz_asks::now(&game)).unwrap_or_default()
    }
}
