//! Authoritative loadouts for fresh spawns, rescues and defibrillation.
use crate::any_dict::AnySet as _;
use super::{Obj, dict, int, obj, pickup};
use crate::{
    stock::Stock,
    zz_tick::{GSSimZzTick, as_obj},
};
use godot::{
    classes::{Node, ResourceLoader},
    prelude::*,
};

static GAME: Stock = Stock::new("zz_game.gd", &["_equip", "_disarm"]);
static IMMUNITY: Stock = Stock::new("gs_damage_immunity.gd", &["set_immune", "clear"]);

fn immunity(game: &Obj, entity: i64) {
    let Some(mut resolver) = obj(game, "combat").and_then(|combat| obj(&combat, "resolver")) else {
        return;
    };
    let mut immune = if let Some(immune) = obj(&resolver, "immunity") {
        immune
    } else {
        let Some(mut script) = ResourceLoader::singleton()
            .load("res://addons/gs_combat/resolve/gs_damage_immunity.gd")
        else {
            return;
        };
        let Some(immune) = as_obj(&script.call("new", &[])) else {
            return;
        };
        resolver.set("immunity", &immune.to_variant());
        immune
    };
    let kinds = crate::zz_asks::default_class().map_or_else(VarArray::new, |def| {
        def.get("immune_to").try_to().unwrap_or_default()
    });
    if !IMMUNITY.extends(&immune) || IMMUNITY.own(&immune) != 0 {
        immune.call("set_immune", vslice![entity, kinds]);
        return;
    }
    let revision = int(&immune, "revision") + 1;
    immune.set("revision", &revision.to_variant());
    let mut rows = dict(&immune, "_by_entity");
    if kinds.is_empty() {
        rows.remove(entity);
        return;
    }
    let mut immune_to = Dictionary::<StringName, bool>::new();
    for item in kinds.iter_shared() {
        immune_to.set(&StringName::from(&item.stringify()), true);
    }
    rows.set(entity, &immune_to);
}

fn disarm(game: &mut Obj, player: &mut Obj) {
    if GAME.own(game) & 2 != 0 {
        game.call("_disarm", vslice![*player]);
        return;
    }
    let Some(mut node) = obj(player, "weapons").and_then(|rig| rig.try_cast::<Node>().ok()) else {
        return;
    };
    if let Ok(mut parent) = player.clone().try_cast::<Node>() {
        parent.remove_child(&node);
    }
    node.queue_free();
    player.set("weapons", &Variant::nil());
    game.emit_signal("player_disarmed", vslice![player.get("player_id")]);
}

pub(crate) fn equip(game: &mut Obj, player: &mut Obj, fresh: bool) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("_equip", vslice![*player, fresh]);
        return;
    }
    disarm(game, player);
    let Some(config) = obj(game, "config") else {
        return;
    };
    let entity = int(player, "entity_id");
    if entity != 0 {
        immunity(game, entity);
    }
    let mut ids = Vec::new();
    if let Some(def) = obj(player, "class_def") {
        let kit = def.get("loadout_id").stringify().to_string();
        ids.extend(
            kit.split(',')
                .filter(|v| !v.is_empty())
                .map(|v| StringName::from(v.trim())),
        );
    }
    if ids.is_empty() {
        let kit = config.get("start_weapons").to::<PackedStringArray>();
        ids.extend(kit.as_slice().iter().map(StringName::from));
    }
    for weapon in ids.iter().take(if fresh { ids.len() } else { 1 }) {
        let id = pickup::resolve(game, weapon.clone());
        pickup::give(game, player, &id);
    }
    if fresh {
        player.set("medkits", &config.get("start_medkits"));
        player.set("pills", &config.get("start_pills"));
        let defibs = if int(&config, "start_defibs") > 0 {
            int(&config, "defib_charges")
        } else {
            0
        };
        player.set("defibs", &defibs.to_variant());
    }
    if let Some(weapon) = ids.first() {
        let id = pickup::resolve(game, weapon.clone());
        pickup::select(game, player, &id);
    }
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn equip_player(mut game: Obj, mut player: Obj, fresh: bool) {
        let _entered = crate::stock::entered(&game, "_equip");
        equip(&mut game, &mut player, fresh);
    }
    #[func]
    fn disarm_player(mut game: Obj, mut player: Obj) {
        let _entered = crate::stock::entered(&game, "_disarm");
        disarm(&mut game, &mut player);
    }
    #[func]
    fn arm_player(mut game: Obj, mut player: Obj, id: StringName) -> bool {
        let _entered = crate::stock::entered(&game, "arm");
        let id = pickup::resolve(&game, id);
        pickup::give(&mut game, &mut player, &id)
    }
    #[func]
    fn draw_weapon(mut game: Obj, player: Obj, id: StringName) {
        let _entered = crate::stock::entered(&game, "_draw");
        let id = pickup::resolve(&game, id);
        pickup::select(&mut game, &player, &id);
    }
}
