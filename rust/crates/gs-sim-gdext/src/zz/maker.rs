//! The map's NPC maker. A failed placement and a death both return a live
//! slot, but never reclaim one of the maker's lifetime spawn count.
use crate::any_dict::AnySet as _;
use crate::{
    game_frame::obj,
    map_entities::{event, key, origin, output},
    map_queue::schedule,
    stock::Stock,
    zz_asks::dict,
    zz_tick::{GSSimZzTick, Obj, flag, int},
};
use godot::prelude::*;
static MAKER: Stock = Stock::new(
    "zz_npc_maker.gd",
    &[
        "_input",
        "_enabled_changed",
        "child_gone",
        "key_float",
        "on_map_spawn",
    ],
);
static MECHANICS: Stock = Stock::new("zz_mechanics.gd", &["maker_child_gone"]);

fn number(node: &Obj, name: &str, default: f64) -> f64 {
    if MAKER.own(node) & 8 != 0 {
        return node.clone().call("key_float", vslice![name, default]).to();
    }
    let value = key(node, name);
    if value.is_empty() {
        default
    } else {
        value.to_string().parse().unwrap_or_default()
    }
}

fn limit(node: &Obj) -> i64 {
    let count = number(node, "maxnpccount", 1.) as i64;
    if count >= 0 { count } else { 1 << 30 }
}

fn arm(node: &mut Obj, io: &mut Obj) {
    let seconds = number(node, "spawnfrequency", 5.);
    if seconds <= 0. || int(node, "_spawned") >= limit(node) {
        node.set("_armed", &false.to_variant());
        return;
    }
    let generation = int(node, "_gen") + 1;
    node.set("_gen", &generation.to_variant());
    node.set("_armed", &true.to_variant());
    schedule(
        io,
        node.clone(),
        "__beat".into(),
        GString::from(generation.to_string().as_str()),
        seconds,
    );
}

fn spawn(node: &mut Obj, io: &mut Obj, actor: &Variant) {
    let cap = number(node, "maxlivechildren", 5.) as i64;
    let live = int(node, "_live");
    let spawned = int(node, "_spawned");
    if spawned >= limit(node) || (cap > 0 && live >= cap) {
        return;
    }
    node.set("_spawned", &(spawned + 1).to_variant());
    node.set("_live", &(live + 1).to_variant());
    let place = origin(node, io);
    event(
        io,
        "npc_spawn",
        vdict! {"maker"=>int(node,"index"),"template"=>&key(node,"templatename"),"at"=>place,"yaw"=>0.0},
    );
    output(io, node, "OnSpawnNPC", actor.clone(), GString::new());
    if int(node, "_spawned") >= limit(node) {
        output(io, node, "OnAllSpawned", actor.clone(), GString::new());
    }
}

static ENTITY_MAKER: Stock = Stock::new("zz_entity_maker.gd", &["_input"]);
static TEMPLATE: Stock = Stock::new("gs_map_template.gd", &[]);
static IO: Stock = Stock::new("gs_map_io.gd", &["find"]);

fn entity_maker(node: &mut Obj, io: &mut Obj, name: &str, actor: &Variant) -> bool {
    if !matches!(name, "forcespawn" | "forcespawnatentityorigin") {
        return false;
    }
    if !flag(node, "enabled") {
        return true;
    }
    let target = key(node, "entitytemplate");
    let templates = if IO.own(io) != 0 {
        crate::zz_tick::rows(&io.call("find", vslice![target]))
    } else {
        crate::map_queue::resolve(io, target, Variant::nil(), Variant::nil())
            .iter_shared()
            .collect()
    };
    let mut made = 0i64;
    for item in templates {
        let Some(mut template) = crate::zz_tick::as_obj(&item) else {
            continue;
        };
        if TEMPLATE.extends(&template)
            && crate::map_entities::accept(
                io,
                &mut template,
                &"ForceSpawn".to_variant(),
                &GString::new().to_variant(),
                actor,
                &node.to_variant(),
            )
        {
            made += 1;
        }
    }
    let at = origin(node, io);
    event(
        io,
        "maker_spawn",
        vdict! {"maker"=>int(node,"index"),"at"=>at,"templates"=>made},
    );
    output(io, node, "OnEntitySpawned", actor.clone(), GString::new());
    true
}

static TEXT: Stock = Stock::new(
    "zz_game_text.gd",
    &["_input", "has_spawnflag", "key_float", "key"],
);

fn text_input(node: &mut Obj, io: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    match name {
        "display" => {
            if flag(node, "enabled") {
                let hooks = TEXT.own(node);
                let all = if hooks & 2 != 0 {
                    node.call("has_spawnflag", vslice![1i64]).booleanize()
                } else {
                    key(node, "spawnflags").to_float() as i64 & 1 != 0
                };
                let hold = if hooks & 4 != 0 {
                    node.call("key_float", vslice!["holdtime", 2.0f64]).to()
                } else {
                    let value = key(node, "holdtime");
                    if value.is_empty() {
                        2.
                    } else {
                        value.to_float() as f64
                    }
                };
                let color = if hooks & 8 != 0 {
                    node.call("key", vslice!["color", "255 255 255"])
                        .stringify()
                } else {
                    node.get("keys")
                        .to::<VarDictionary>()
                        .get("color")
                        .map_or_else(|| GString::from("255 255 255"), |v| v.stringify())
                };
                event(
                    io,
                    "hud_text",
                    vdict! {"entity"=>int(node,"index"),"message"=>&key(node,"message"),"all"=>all || actor.get_type()!=VariantType::OBJECT,"hold"=>hold,"color"=>&color,"activator"=>actor},
                );
            }
            true
        }
        "settext" => {
            node.get("keys").to::<VarDictionary>().set("message", param);
            true
        }
        _ => false,
    }
}

pub(crate) fn input(
    node: &mut Obj,
    io: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    if TEXT.extends(node) && TEXT.own(node) & 1 == 0 {
        return Some(text_input(node, io, name, param, actor));
    }
    if ENTITY_MAKER.extends(node) && ENTITY_MAKER.own(node) == 0 {
        return Some(entity_maker(node, io, name, actor));
    }
    if !MAKER.extends(node) || MAKER.own(node) & 1 != 0 {
        return None;
    }
    Some(command(node, io, name, param, actor))
}

fn command(node: &mut Obj, io: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    match name {
        "spawn" => spawn(node, io, actor),
        "__beat" => {
            if flag(node, "enabled")
                && flag(node, "_armed")
                && param.to_string() == int(node, "_gen").to_string()
            {
                spawn(node, io, actor);
                arm(node, io);
            }
        }
        "setmaxchildren" => dict(node, "keys").set("maxnpccount", param),
        "addmaxchildren" => {
            let value = number(node, "maxnpccount", 1.)
                + param.to_string().parse::<f64>().unwrap_or_default();
            dict(node, "keys").set("maxnpccount", &value.to_variant().stringify());
        }
        "setspawnfrequency" => dict(node, "keys").set("spawnfrequency", param),
        "setmaxlivechildren" => dict(node, "keys").set("maxlivechildren", param),
        "setminspawndistance" => {}
        _ => return false,
    }
    true
}

pub(crate) fn enable(node: &mut Obj, io: &mut Obj, on: bool) {
    let gen_now = (int(node, "_gen") + 1).to_variant();
    node.set("_gen", &gen_now);
    node.set("_armed", &false.to_variant());
    if on {
        arm(node, io);
    }
}

/// A maker copied from a template starts on that same delivery's clock.
pub(crate) fn start(node: &mut Obj, io: &mut Obj) -> bool {
    if !MAKER.extends(node) || MAKER.own(node) & 16 != 0 {
        return false;
    }
    if flag(node, "enabled") {
        arm(node, io);
    }
    true
}

pub(crate) fn manages(node: &Obj) -> bool {
    MAKER.extends(node) && MAKER.own(node) & 2 == 0
}

fn child_gone(node: &mut Obj, io: &mut Obj) {
    let live = (int(node, "_live") - 1).max(0);
    node.set("_live", &live.to_variant());
    if live == 0 {
        output(
            io,
            node,
            "OnAllLiveChildrenDead",
            Variant::nil(),
            GString::new(),
        );
    }
    if flag(node, "enabled") && !flag(node, "_armed") {
        arm(node, io);
    }
}

pub(crate) fn gone(mechanics: &mut Obj, maker: i64) {
    if !MECHANICS.extends(mechanics) || MECHANICS.own(mechanics) != 0 {
        mechanics.call("maker_child_gone", vslice![maker]);
        return;
    }
    let Some(mut io) = obj(mechanics, "_logic") else {
        return;
    };
    let Some(mut node) = dict(&io, "_by_index")
        .get(maker)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    if !node.has_method("child_gone") {
        return;
    }
    if MAKER.extends(&node) && MAKER.own(&node) & 4 == 0 {
        child_gone(&mut node, &mut io);
    } else {
        node.call("child_gone", vslice![io]);
    }
    crate::map_io::settle(&mut io);
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func(gd_self)]
    fn connect_maker(this: Gd<Self>, game: Obj, mut horde: Obj) {
        horde.connect(
            "maker_child_gone",
            &this.callable("maker_removed").bindv(&varray![&game]),
        );
    }

    #[func]
    fn maker_removed(&self, maker: i64, game: Obj) {
        if let Some(mut mechanics) = obj(&game, "map").and_then(|map| obj(&map, "mechanics")) {
            gone(&mut mechanics, maker);
        }
    }

    #[func]
    fn maker_gone(mut mechanics: Obj, maker: i64) {
        let _entered = crate::stock::entered(&mechanics, "maker_child_gone");
        gone(&mut mechanics, maker);
    }
    #[func]
    fn child_gone(mut node: Obj, mut io: Obj) {
        child_gone(&mut node, &mut io);
    }
    #[func]
    fn start_maker(mut node: Obj, mut io: Obj) {
        if flag(&node, "enabled") {
            arm(&mut node, &mut io);
        }
    }
    #[func]
    fn enable_maker(mut node: Obj, mut io: Obj, on: bool) {
        enable(&mut node, &mut io, on);
    }
    #[func]
    fn game_text(
        mut node: Obj,
        mut io: Obj,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        text_input(&mut node, &mut io, &name.to_string(), &param, &actor)
    }
    #[func]
    fn entity_maker(mut node: Obj, mut io: Obj, name: GString, actor: Variant) -> bool {
        entity_maker(&mut node, &mut io, &name.to_string(), &actor)
    }
    #[func]
    fn maker_input(
        mut node: Obj,
        mut io: Obj,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        command(&mut node, &mut io, &name.to_string(), &param, &actor)
    }
}
