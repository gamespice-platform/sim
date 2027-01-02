//! The client attaches ribbons when a figure appears and keeps its decoded
//! texture with the emitter, so a redraw only submits the current strip.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::game_frame::{num, obj};
use crate::net_glue::int;
use crate::stock::Stock;
use godot::classes::{
    CanvasItemMaterial, Image, ImageTexture, Material, Node, Script, StandardMaterial3D, Texture2D,
    Time,
};
type Obj = Gd<Object>;
const META: &str = "gs_trail_emitter";
static REGISTRY: Stock = Stock::new(
    "gs_trail_registry.gd",
    &[
        "get_def",
        "texture_for",
        "image_bytes",
        "has_image",
        "is_remote",
    ],
);
static CLIENT: Stock = Stock::new(
    "gs_trail_client.gd",
    &["_apply", "apply_missing", "_awaiting_image"],
);
static FLAT: Stock = Stock::new("gs_trail_emitter_2d.gd", &["set_trail"]);
static SOLID: Stock = Stock::new("gs_trail_emitter.gd", &["set_trail", "_material"]);
fn definition(reg: &Obj, id: &GString) -> Option<Obj> {
    if REGISTRY.own(reg) & 1 != 0 {
        return reg.clone().call("get_def", vslice![*id]).try_to().ok();
    }
    reg.get("_defs")
        .to::<VarDictionary>()
        .get(id)?
        .try_to()
        .ok()
}
fn bytes(reg: &Obj, def: &Obj) -> PackedByteArray {
    let id = def.get("id");
    if REGISTRY.own(reg) & 4 != 0 {
        return reg.clone().call("image_bytes", vslice![id]).to();
    }
    reg.get("_remote")
        .to::<VarDictionary>()
        .get(&id)
        .or_else(|| {
            reg.get("_images")
                .to::<VarDictionary>()
                .get(&def.get("image"))
        })
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn texture(reg: &Obj, def: &Obj) -> Option<Gd<Texture2D>> {
    if REGISTRY.own(reg) & 2 != 0 {
        return reg
            .clone()
            .call("texture_for", vslice![def.get("id")])
            .try_to()
            .ok();
    }
    let bytes = bytes(reg, def);
    if bytes.is_empty() {
        return None;
    }
    let mut image = Image::new_gd();
    let name = def.get("image").to_string().to_ascii_lowercase();
    let result = if name.ends_with(".png") {
        image.load_png_from_buffer(&bytes)
    } else {
        image.load_webp_from_buffer(&bytes)
    };
    if result != godot::global::Error::OK {
        return None;
    }
    ImageTexture::create_from_image(&image).map(Gd::upcast::<Texture2D>)
}
fn waiting(client: &mut Obj, reg: &Obj, def: &Obj) -> bool {
    if CLIENT.own(client) & 4 != 0 {
        return client.call("_awaiting_image", vslice![*def]).booleanize();
    }
    let id = def.get("id");
    let hooks = REGISTRY.own(reg);
    let remote = if hooks & 16 != 0 {
        reg.clone().call("is_remote", vslice![id]).booleanize()
    } else {
        reg.get("_remote").to::<VarDictionary>().contains_key(&id)
    };
    if !remote || !client.get("image_fn").to::<Callable>().is_valid() {
        return false;
    }
    let ready = if hooks & 8 != 0 {
        reg.clone().call("has_image", vslice![id]).booleanize()
    } else {
        !bytes(reg, def).is_empty()
    };
    if ready {
        return false;
    }
    let url = def.get("image_url");
    let fetching = client.get("_fetching");
    if fetching.call("has", vslice![url]).booleanize() {
        return true;
    }
    let time = Time::singleton().get_ticks_msec() as i64;
    let failure = client.get("_failed_at").call("get", vslice![url]);
    if !failure.is_nil() && time - int(&failure) < 60000 {
        return false;
    }
    fetching.call("set", vslice![url, true]);
    client.call_deferred("_fetch_image", vslice![*def]);
    true
}

fn material(emitter: &Obj, def: &Obj) -> Option<Gd<Material>> {
    if SOLID.own(emitter) & 2 != 0 {
        return emitter.clone().call("_material", &[]).try_to().ok();
    }
    let mut m = StandardMaterial3D::new_gd();
    for (key, val) in [
        ("shading_mode", 0i64),
        ("transparency", 1),
        ("cull_mode", 2),
    ] {
        m.set(key, &val.to_variant());
    }
    m.set("vertex_color_use_as_albedo", &true.to_variant());
    m.set("texture_repeat", &false.to_variant());
    m.set("blend_mode", &blend(def).to_variant());
    if let Some(reg) = obj(emitter, "registry") {
        m.set("albedo_texture", &texture(&reg, def).to_variant());
    }
    Some(m.upcast())
}
fn blend(def: &Obj) -> i64 {
    match def.get("blend").to_string().as_str() {
        "add" => 1,
        "mul" => 3,
        _ => 0,
    }
}
fn set(emitter: &mut Obj, def: Option<Obj>, flat: bool) {
    emitter.set("def", &def.to_variant());
    if def.is_none()
        && let Ok(mut native) = emitter.get("_native").try_to::<Gd<GSSimWornTrail>>()
    {
        native.bind_mut().clear();
    }
    if flat {
        let mut m = CanvasItemMaterial::new_gd();
        m.set("blend_mode", &def.as_ref().map_or(0, blend).to_variant());
        emitter.set("material", &m.to_variant());
        let image =
            def.and_then(|def| obj(emitter, "registry").and_then(|reg| texture(&reg, &def)));
        emitter.set("_image", &image.to_variant());
        emitter.call("queue_redraw", &[]);
    } else if let Some(mut mesh) = obj(emitter, "_mesh_node") {
        mesh.set(
            "material_override",
            &def.and_then(|d| material(emitter, &d)).to_variant(),
        );
    }
}

pub(super) fn draw(node: Gd<Node2D>) {
    let Ok(mut trail) = node.get("_native").try_to::<Gd<GSSimWornTrail>>() else {
        return;
    };
    if node.get("def").is_nil() {
        return;
    }
    let texture = node
        .get("_image")
        .try_to::<Gd<Texture2D>>()
        .map_or(Rid::Invalid, |t| t.get_rid());
    trail.bind_mut().draw_flat(node.get_canvas_item(), texture);
}

fn existing(figure: &Gd<Node>) -> Option<Gd<Node>> {
    if !figure.has_meta(META) {
        return None;
    }
    figure
        .get_meta(META)
        .try_to::<Gd<Node>>()
        .ok()
        .filter(|node| node.is_instance_valid() && !node.is_queued_for_deletion())
}

fn figure(client: &Obj, actor: i64) -> Option<Gd<Node>> {
    let lookup = client.get("node_for").to::<Callable>();
    if !lookup.is_valid() {
        return None;
    }
    lookup
        .call(vslice![actor])
        .try_to::<Gd<Node>>()
        .ok()
        .filter(Gd::is_instance_valid)
}

fn attach(client: &mut Obj, actor: i64, mut figure: Gd<Node>) {
    if CLIENT.own(client) & 1 != 0 {
        client.call("_apply", vslice![actor]);
        return;
    }
    if let Some(mut old) = existing(&figure) {
        old.queue_free();
    }
    if figure.has_meta(META) {
        figure.remove_meta(META);
    }
    let Some(id) = client
        .get("worn")
        .to::<VarDictionary>()
        .get(actor)
        .map(|v| v.stringify())
        .filter(|id| !id.is_empty())
    else {
        return;
    };
    let Some(reg) = obj(client, "registry") else {
        return;
    };
    let Some(def) = definition(&reg, &id) else {
        return;
    };
    if waiting(client, &reg, &def) {
        return;
    }
    let flat = figure.is_class("Node2D");
    let file = if flat {
        "res://addons/gs_trail/gs_trail_emitter_2d.gd"
    } else {
        "res://addons/gs_trail/gs_trail_emitter.gd"
    };
    let Some(mut script) = try_load::<Script>(file).ok() else {
        return;
    };
    let Ok(mut emitter) = script.call("new", &[]).try_to::<Gd<Node>>() else {
        return;
    };
    emitter.set("registry", &reg.to_variant());
    figure.add_child(&emitter);
    if (if flat { &FLAT } else { &SOLID }).own(&emitter) & 1 != 0 {
        emitter.call("set_trail", vslice![def]);
    } else {
        set(&mut emitter.clone().upcast(), Some(def), flat);
    }
    figure.set_meta(META, &emitter.to_variant());
}

fn missing(client: &mut Obj) -> i64 {
    let mut count = 0;
    for (key, _) in client.get("worn").to::<VarDictionary>().iter_shared() {
        let actor = int(&key);
        if let Some(figure) = figure(client, actor)
            && existing(&figure).is_none()
        {
            attach(client, actor, figure.clone());
            if existing(&figure).is_some() {
                count += 1;
            }
        }
    }
    count
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTrailClient {}
#[godot_api]
impl GSSimTrailClient {
    /// `GSTrailMessage.valid_wire_id`: the check the wire decode makes, for ids that came another way.
    #[func]
    fn wire_id_ok(id: GString) -> bool {
        wire_id(&id)
    }
    #[func(gd_self)]
    fn apply_missing(this: Gd<Self>) -> i64 {
        missing(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _apply(this: Gd<Self>, actor: i64) {
        let _entered = crate::stock::entered(&this, "_apply");
        let mut client = this.upcast::<Object>();
        if let Some(figure) = figure(&client, actor) {
            attach(&mut client, actor, figure);
        }
    }
}
#[godot_api(secondary)]
impl GSSimTrailNode {
    #[func(gd_self)]
    fn set_trail(this: Gd<Self>, def: Option<Obj>) {
        set(&mut this.upcast(), def, false);
    }
}
#[godot_api(secondary)]
impl GSSimTrail2DNode {
    #[func(gd_self)]
    fn set_trail(this: Gd<Self>, def: Option<Obj>) {
        set(&mut this.upcast(), def, true);
    }
}

fn game(host: &Obj) -> Option<Obj> {
    let reg = obj(host, "_services_script")?;
    reg.get("_services")
        .to::<VarDictionary>()
        .get(&StringName::from("gs_game_client"))?
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid)
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTmcTrailLink {
    base: Base<Node>,
}
#[godot_api]
impl godot::classes::INode for GSSimTmcTrailLink {
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let t = num(&host, "_tick") + delta;
        let due = t >= 0.5;
        host.set("_tick", &(if due { 0. } else { t }).to_variant());
        if !due {
            return;
        }
        if let Some(mut client) = obj(&host, "client")
            && !client.get("worn").to::<VarDictionary>().is_empty()
        {
            if CLIENT.own(&client) & 2 != 0 {
                client.call("apply_missing", &[]);
            } else {
                missing(&mut client);
            }
        }
        if let Some(menu) = game(&host).and_then(|game| obj(&game, "menu"))
            && host.get("_menu") != menu.to_variant()
        {
            host.set("_menu", &menu.to_variant());
            if let Some(mut script) = obj(&host, "_menu_script") {
                let setup = Callable::from_object_method(&host, "_setup");
                script.call("add_to", vslice![menu, setup]);
            }
        }
    }
}
#[godot_api]
impl GSSimTmcTrailLink {
    #[func(gd_self)]
    fn _figure(this: Gd<Self>, actor: i64) -> Option<Gd<Node>> {
        let host = this.upcast::<Object>();
        let game = game(&host)?;
        if !game.has_meta("gs_game_figure_fn") {
            return None;
        }
        let lookup = game
            .get_meta("gs_game_figure_fn")
            .try_to::<Callable>()
            .ok()?;
        if !lookup.is_valid() {
            return None;
        }
        lookup
            .call(vslice![actor])
            .try_to::<Gd<Node>>()
            .ok()
            .filter(Gd::is_instance_valid)
    }
}
