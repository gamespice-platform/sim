//! Pack voices and their shared viewport player. The stock player registers a gun's own layers on first use.
use super::{aw_sound, rig_hooks::GSSimRigHooks};
use crate::shot_player::register;
use crate::stock::Stock;
use godot::classes::{Object, ResourceLoader, Script};
use godot::prelude::*;
use godot::tools::try_load;
type Obj = Gd<Object>;
const PLAYER: &str = "res://addons/gs_audio/runtime/gs_shot_player.gd";
const MANAGER: &str = "res://addons/gs_audio/runtime/gs_audio_manager.gd";
const ENCLOSURE: &str = "res://addons/gs_audio/runtime/gs_audio_enclosure.gd";
const CATALOGUE: &str = "res://addons/gs_audio/core/gs_audio_catalogue.gd";
const STOCK: &str = "res://addons/gs_audio/core/gs_audio_shot_stock.gd";
const LAYERS: &str = "res://addons/fc_weapons/view/aw_shot_layers.gd";
const PACK: &str = "res://addons/fc_weapons/aw_weapon_pack.gd";
const GUNS: &str = "res://addons/fc_weapons/content/aw_pack_guns.gd";
const CUES: &str = "res://addons/fc_weapons/view/aw_modern_cues.gd";
static HOOKS: Stock = Stock::new("aw_shot_layers.gd", &["setup", "_register_gun"]);

pub(super) fn available() -> bool {
    let mut loader = ResourceLoader::singleton();
    [PLAYER, MANAGER, ENCLOSURE, CATALOGUE, STOCK]
        .iter()
        .all(|path| loader.exists(*path))
}

fn make(path: &str) -> Option<Obj> {
    try_load::<Script>(path)
        .ok()?
        .call("new", &[])
        .try_to()
        .ok()
}
pub(super) fn new() -> Option<Gd<Node>> {
    make(LAYERS)?.try_cast().ok()
}

use super::aw_sound::table;

pub(crate) fn gun_shot(gun: &StringName) -> Option<Obj> {
    let guns = try_load::<Script>(GUNS).ok()?;
    let pack = try_load::<Script>(PACK).ok()?;
    let layers = try_load::<Script>(LAYERS).ok()?;
    let cues = try_load::<Script>(CUES).ok()?;
    let class = crate::any_dict::element(&guns.get("classes"))
        .get(gun)
        .or_else(|| {
            let id = if table(&cues, "CUES").contains_key(gun) {
                aw_sound::modern(gun)
            } else {
                gun.clone()
            };
            table(&pack, "SOUND_CLASSES").get(&id)
        })?
        .to::<StringName>();
    if class.is_empty() || !aw_sound::gun(gun).2 || !available() {
        return None;
    }
    let base = table(&layers, "ROOM_FROM").get(&class).map_or_else(
        || {
            if class == "suppressed" {
                "light".into()
            } else {
                class.clone()
            }
        },
        |v| v.to(),
    );
    let mut def = register::stock(&base)?;
    def.set(
        "id",
        &StringName::from(&format!("aw_gun_{gun}")).to_variant(),
    );
    let dir = crate::any_dict::element(&guns.get("dirs"))
        .get(gun)
        .map_or_else(
            || format!("res://addons/fc_weapons/assets/sounds/{gun}/"),
            |v| v.stringify().to_string(),
        );
    let mut loader = ResourceLoader::singleton();
    for layer in [
        "attack",
        "body",
        "tail_outdoor",
        "far",
        "suppressed_body",
        "suppressed_far",
    ] {
        let mut paths = PackedStringArray::new();
        loop {
            let file = format!("{dir}{layer}_{}.ogg", paths.len());
            if !loader.exists(&file) {
                break;
            }
            paths.push(&GString::from(&file));
        }
        if !paths.is_empty() {
            def.set(layer, &paths.to_variant());
        }
    }
    let gain = table(&layers, "LOUDER");
    let lift = gain
        .get(gun)
        .or_else(|| gain.get(&class))
        .map_or(0.0, |v| v.to::<f64>());
    def.set("lift_db", &lift.to_variant());
    Some(def)
}

pub(crate) fn register_gun(layers: &mut Obj, gun: &StringName) {
    if !HOOKS.extends(layers) || HOOKS.own(layers) & 2 != 0 {
        layers.call("_register_gun", vslice![*gun]);
        return;
    }
    let Some(shot) = gun_shot(gun) else { return };
    if let Ok(mut player) = layers.get("player").try_to::<Gd<Node>>()
        && register::register(&mut player, shot)
    {
        layers.get("_guns").to::<VarDictionary>().set(gun, true);
    }
}

pub(super) fn setup(layers: &mut Gd<Node>, bus: &StringName, first: bool) -> bool {
    if !HOOKS.extends(layers) || HOOKS.own(layers) & 1 != 0 {
        return layers.call("setup", vslice![*bus, first]).booleanize();
    }
    setup_stock(layers, bus, first)
}

pub(super) fn setup_stock(layers: &mut Gd<Node>, bus: &StringName, first: bool) -> bool {
    if layers.get("_ready_ok").booleanize() {
        return true;
    }
    if !available() {
        return false;
    }
    let (Ok(stock), Some(mut manager), Some(catalogue), Some(mut room), Some(mut player)) = (
        try_load::<Script>(STOCK),
        make(MANAGER),
        make(CATALOGUE),
        make(ENCLOSURE),
        make(PLAYER),
    ) else {
        return false;
    };
    layers.set("_stock", &stock.to_variant());
    layers.set("manager", &manager.to_variant());
    manager.set("catalogue", &catalogue.to_variant());
    for key in [
        "register_as_service",
        "apply_mixer_to_buses",
        "limit_master",
    ] {
        manager.set(key, &false.to_variant());
    }
    let Ok(node) = manager.clone().try_cast::<Node>() else {
        return false;
    };
    layers.add_child(&node);
    if !manager
        .call("setup", &[])
        .try_to::<Obj>()
        .is_ok_and(|result| result.get("ok").booleanize())
    {
        return false;
    }
    layers.set("enclosure", &room.to_variant());
    room.set("send_bus", &bus.to_variant());
    let Ok(node) = room.clone().try_cast::<Node>() else {
        return false;
    };
    layers.add_child(&node);
    layers.set("player", &player.to_variant());
    player.set("manager", &manager.to_variant());
    player.set(
        "min_lift_db",
        &if first { 5.0f64 } else { 0.0 }.to_variant(),
    );
    player.set("enclosure", &room.to_variant());
    let Ok(mut player) = player.try_cast::<Node>() else {
        return false;
    };
    layers.add_child(&player);
    let Some(config) = layers.get_script() else {
        return false;
    };
    let names = config
        .get_script_constant_map()
        .get("STOCK_CLASSES")
        .map_or_else(VarArray::new, |v| crate::any_dict::array(v.to()));
    for class in names.iter_shared() {
        let Some(def) = register::stock(&class.to()) else {
            return false;
        };
        if !register::register(&mut player, def) {
            return false;
        }
    }
    if config
        .get_path()
        .to_string()
        .ends_with("/zee_shot_layers.gd")
    {
        layers.set("_ready_ok", &true.to_variant());
        return true;
    }
    let Ok(pack) = try_load::<Script>(PACK) else {
        return false;
    };
    let Ok(guns) = try_load::<Script>(GUNS) else {
        return false;
    };
    for ids in [
        table(&pack, "SOUND_CLASSES"),
        crate::any_dict::element(&guns.get("dirs")),
    ] {
        for gun in ids.keys_array().iter_shared() {
            register_gun(&mut layers.clone().upcast(), &gun.to());
        }
    }
    layers.set("_ready_ok", &true.to_variant());
    let follow_camera = layers.get("follow_camera").booleanize();
    layers.set_process(follow_camera);
    true
}

pub(super) fn shared(mut pool: Gd<Node>, bus: &StringName) -> Option<Gd<Node>> {
    let mut own = pool.get("_layers").to::<VarDictionary>();
    if let Some(layers) = own
        .get(bus)
        .and_then(|v| v.try_to::<Gd<Node>>().ok())
        .filter(Gd::is_instance_valid)
    {
        return layers.get("_ready_ok").booleanize().then_some(layers);
    }
    if !pool.is_inside_tree() || !available() {
        own.set(bus, &Variant::nil());
        return None;
    }
    let mut layers = new()?;
    layers.set("follow_camera", &true.to_variant());
    pool.add_child(&layers);
    own.set(bus, &layers);
    setup(&mut layers, bus, false).then_some(layers)
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_setup_layers(mut layers: Gd<Node>, bus: StringName, first: bool) -> bool {
        setup_stock(&mut layers, &bus, first)
    }
    #[func]
    fn aw_gun_shot(gun: StringName) -> Option<Obj> {
        gun_shot(&gun)
    }
    #[func]
    fn aw_register_gun(mut layers: Gd<Node>, gun: StringName) {
        let _entered = crate::stock::entered(&layers, "_register_gun");
        register_gun(&mut layers.clone().upcast(), &gun)
    }
    #[func]
    fn aw_shared_layers(pool: Gd<Node>, bus: StringName) -> Option<Gd<Node>> {
        shared(pool, &bus)
    }
}
