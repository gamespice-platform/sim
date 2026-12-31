//! Loot on the floor: add, price, move and collect on both the local and remote paths.
use super::{GSSimZzFrame, Obj, obj};
use crate::{stock::Stock, zz::scene::GSSimZombieScene, zz_asks::dict};
use godot::classes::{
    BoxMesh, Label3D, MeshInstance3D, Node3D, OmniLight3D, PackedScene, StandardMaterial3D, Time,
};
use godot::prelude::*;

static VIEW: Stock = Stock::new(
    "zz_world_view.gd",
    &[
        "add_loot",
        "remove_loot",
        "set_loot_price",
        "move_loot_many",
        "_box",
        "_material",
    ],
);
pub(super) fn script(view: &Obj, key: &str) -> Option<Obj> {
    let mut current = view.get_script();
    while let Some(s) = current {
        if let Some(found) = s
            .get_script_constant_map()
            .get(key)
            .and_then(|v| v.try_to::<Obj>().ok())
        {
            return Some(found);
        }
        current = s.get_base_script();
    }
    None
}

pub(super) fn scene(view: &Obj) -> Option<Gd<GSSimZombieScene>> {
    view.get("_scene").try_to().ok()
}

fn remove(view: &mut Obj, id: i64) {
    if VIEW.own(view) & 2 != 0 {
        view.call("remove_loot", vslice![id]);
        return;
    }
    let node = dict(view, "_loot")
        .remove(id)
        .and_then(|v| v.try_to::<Gd<Node3D>>().ok());
    if let Some(mut scene) = scene(view) {
        scene.bind_mut().drop_loot(id);
    }
    if let Some(mut node) = node
        && node.is_instance_valid()
    {
        if node.has_meta("turn") {
            view.set_meta("gone_at", &node.get_global_position().to_variant());
            view.set_meta(
                "gone_msec",
                &Time::singleton().get_ticks_msec().to_variant(),
            );
        }
        node.queue_free();
    }
}

pub(super) fn material(view: &Obj, colour: Color) -> Gd<StandardMaterial3D> {
    let mut shapes = dict(view, "_materials");
    let key = colour.to_html();
    if let Some(m) = shapes.get(&key) {
        m.to::<Gd<StandardMaterial3D>>()
    } else {
        let mut m = StandardMaterial3D::new_gd();
        m.set_albedo(colour);
        m.set_roughness(0.6);
        shapes.set(key, &m);
        m
    }
}

pub(super) fn mesh(view: &mut Obj, size: Vector3, colour: Color) -> Gd<Node3D> {
    if VIEW.own(view) & 48 != 0 {
        return view.call("_box", vslice![size, colour]).to();
    }
    let material = material(view, colour);
    let mut shape = BoxMesh::new_gd();
    shape.set_size(size);
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(&shape);
    node.set_material_override(&material);
    node.set_position(Vector3::UP * size.y * 0.5);
    node.upcast()
}

fn model(view: &Obj, id: &str) -> Option<Gd<Node3D>> {
    let root = view.get_script()?.get_path().to_string();
    let prefix = root.rsplit_once("/game/")?.0;
    let path = format!("{prefix}/assets/boxes/{id}.glb");
    godot::tools::try_load::<PackedScene>(&path)
        .ok()?
        .instantiate()?
        .try_cast()
        .ok()
}

fn weapon(view: &mut Obj, node: &mut Gd<Node3D>, item: &StringName) {
    let mut art = crate::gs_weapon::zee::table()
        .and_then(|table| table.get(item))
        .and_then(|v| v.try_to::<Obj>().ok());
    if let Some(art) = art.as_mut() {
        let path = art.get("model_path");
        if let Some(mut model) = crate::gs_weapon::model_cache::instance(&path, true) {
            #[cfg(feature = "world_hold")]
            let turn = if !crate::zz_own::says_again(art, &["orientation"]) {
                crate::weapon_fx::aim::orientation(art.get("model_forward").to())
            } else {
                art.call("orientation", &[]).to::<Basis>()
            };
            #[cfg(not(feature = "world_hold"))]
            let turn = art.call("orientation", &[]).to::<Basis>();
            let basis =
                Basis::from_axis_angle(Vector3::FORWARD, std::f32::consts::FRAC_PI_2) * turn;
            node.add_child(&model);
            model.set_basis(basis);
            model.set_scale(Vector3::ONE * art.get("world_scale").to::<f32>());
            let bounds = Transform3D::new(model.get_basis(), Vector3::ZERO)
                * crate::gs_weapon::model_cache::bounds(&path, true);
            model.set_position(Vector3::UP * (0.004 - bounds.position.y));
            return;
        }
    }
    let fallback = mesh(
        view,
        Vector3::new(0.6, 0.12, 0.2),
        Color::from_rgb(0.3, 0.3, 0.32),
    );
    if let Some(mut cloud) = crate::zz_tick::global("GSCloudAddonSet")
        && cloud.call("late_pending", &[]).booleanize()
        && let Some(mut late) = script(view, "ZzLateArt")
    {
        late.call("lay_down", vslice![node, item, fallback]);
    } else {
        node.add_child(&fallback);
    }
}

pub(super) fn chest_model(view: &Obj, colour: Color) -> Gd<Node3D> {
    let mut chest = model(view, "gold_box").unwrap_or_else(Node3D::new_alloc);
    let mut accent = StandardMaterial3D::new_gd();
    accent.set_albedo(colour);
    accent.set_roughness(0.25);
    accent.set("emission_enabled", &true.to_variant());
    accent.set("emission", &(colour * 0.6).to_variant());
    for part in chest
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut part) = part.try_cast::<MeshInstance3D>() else {
            continue;
        };
        part.set_layer_mask(1);
        part.set("cast_shadow", &0i64.to_variant());
        let Some(mesh) = part.get_mesh() else {
            continue;
        };
        for surface in 0..mesh.get_surface_count() {
            if mesh
                .surface_get_material(surface)
                .is_some_and(|material| material.get_name() == "accent")
            {
                part.set_surface_override_material(surface, &accent);
            }
        }
    }
    if let Some(mut glow) = chest
        .find_child_ex("Glow")
        .owned(false)
        .done()
        .and_then(|n| n.try_cast::<Node3D>().ok())
    {
        glow.set_visible(false);
    }
    chest
}

fn crate_model(view: &Obj, node: &mut Gd<Node3D>, colour: Color) {
    let mut pivot = Node3D::new_alloc();
    pivot.set_name("Crate");
    pivot.set_position(Vector3::UP * 0.225);
    let mut chest = chest_model(view, colour);
    chest.set_position(Vector3::DOWN * 0.225);
    pivot.add_child(&chest);
    node.add_child(&pivot);
    let mut light = OmniLight3D::new_alloc();
    light.set_color(colour);
    light.set("omni_range", &3f64.to_variant());
    light.set("light_energy", &0.8f64.to_variant());
    light.set_position(Vector3::UP * 0.6);
    node.add_child(&light);
    node.set_meta("turn", &pivot.to_variant());
}

fn piece(view: &mut Obj, node: &mut Gd<Node3D>, size: Vector3, colour: Color, position: Vector3) {
    let mut part = mesh(view, size, colour);
    part.set_position(position);
    node.add_child(&part);
}

fn draw(view: &mut Obj, node: &mut Gd<Node3D>, kind: &str, item: &StringName, colour: Color) {
    match kind {
        "weapon" | "throwable" => weapon(view, node, item),
        "ammo" if item == "station" => {
            piece(
                view,
                node,
                Vector3::new(0.8, 0.9, 0.45),
                Color::from_rgb(0.24, 0.3, 0.2),
                Vector3::UP * 0.45,
            );
            piece(
                view,
                node,
                Vector3::new(0.82, 0.12, 0.47),
                Color::from_rgb(0.85, 0.66, 0.12),
                Vector3::UP * 0.68,
            );
        }
        "ammo" => {
            for i in 0..3 {
                piece(
                    view,
                    node,
                    Vector3::new(0.35, 0.22, 0.25),
                    Color::from_rgb(0.32, 0.38, 0.22),
                    Vector3::new(
                        (i % 2) as f32 * 0.38 - 0.19,
                        0.11 + (i / 2) as f32 * 0.22,
                        0.,
                    ),
                );
            }
        }
        "medkit" | "pills" => {
            if let Some(mut unit) = model(view, kind) {
                unit.set_position(Vector3::UP * if kind == "medkit" { 0.04 } else { 0.085 });
                node.add_child(&unit);
            } else if kind == "medkit" {
                piece(
                    view,
                    node,
                    Vector3::new(0.42, 0.14, 0.3),
                    Color::from_rgb(0.92, 0.92, 0.9),
                    Vector3::UP * 0.07,
                );
            } else {
                piece(
                    view,
                    node,
                    Vector3::new(0.09, 0.16, 0.09),
                    Color::from_rgb(0.95, 0.6, 0.15),
                    Vector3::UP * 0.08,
                );
            }
        }
        "defib" => {
            if let Some(mut unit) = script(view, "ZzDefibModel")
                .and_then(|mut s| s.call("instantiate", &[]).try_to::<Gd<Node3D>>().ok())
            {
                unit.set_name("Defib");
                unit.set_rotation_degrees(Vector3::UP * 180.);
                unit.set_scale(Vector3::ONE * 1.5);
                node.add_child(&unit);
            } else {
                piece(
                    view,
                    node,
                    Vector3::new(0.3, 0.16, 0.4),
                    Color::from_rgb(0.85, 0.85, 0.88),
                    Vector3::UP * 0.08,
                );
            }
        }
        "backpack" => {
            let tier = GString::from(item).to_int().clamp(1, 3) as f32;
            piece(
                view,
                node,
                Vector3::new(0.34 + 0.06 * tier, 0.42 + 0.06 * tier, 0.2 + 0.04 * tier),
                Color::from_rgb(0.28, 0.33 - 0.04 * tier, 0.2),
                Vector3::UP * 0.25,
            );
            piece(
                view,
                node,
                Vector3::new(0.3 + 0.06 * tier, 0.08, 0.24 + 0.04 * tier),
                Color::from_rgb(0.2, 0.22, 0.14),
                Vector3::UP * (0.5 + 0.06 * tier),
            );
        }
        "bomb" => {
            if let Some(unit) = model(view, "bomb_ball") {
                node.add_child(&unit);
            } else if let Some(base) = view.get_script()
                && let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(
                    &base
                        .get_path()
                        .to_string()
                        .replace("zz_world_view.gd", "zz_bomb_model.gd"),
                )
                && let Ok(unit) = script.call("build", &[]).try_to::<Gd<Node3D>>()
            {
                node.add_child(&unit);
            }
        }
        "box" => crate_model(view, node, colour),
        _ => {}
    }
}

fn label(view: &Obj, kind: &str, item: &StringName) -> String {
    match kind {
        "bomb" => String::new(),
        "weapon" | "throwable" => {
            let title = script(view, "ZzWeapons")
                .and_then(|s| dict(&s, "_by_id").get(item))
                .and_then(|v| v.try_to::<Obj>().ok())
                .map(|def| def.get("display_name").stringify())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| GString::from(item).capitalize());
            format!("pick up {title}")
        }
        "ammo" => "take ammo".to_owned(),
        "medkit" => "take the medkit".to_owned(),
        "pills" => "take the pills".to_owned(),
        "defib" => "take the defibrillator".to_owned(),
        "backpack" => format!("wear backpack {item}"),
        "box" if item == "unknown" => "take the box".to_owned(),
        "box" => format!("take the {} box", item.to_string().replace('_', " ")),
        _ => "pick up".to_owned(),
    }
}

fn item(view: &mut Obj, id: i64, kind: StringName, item: StringName, at: Vector3, colour: Color) {
    if !VIEW.extends(view) || VIEW.own(view) & 1 != 0 {
        view.call("add_loot", vslice![id, kind, item, at, colour]);
        return;
    }
    remove(view, id);
    let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let mut node = Node3D::new_alloc();
    node.set_name(&format!("Loot_{id}"));
    parent.add_child(&node);
    node.set_global_position(at);
    let name = kind.to_string();
    draw(view, &mut node, &name, &item, colour);
    node.set_meta("label", &label(view, &name, &item).to_variant());
    node.set_meta("kind", &kind.to_variant());
    node.set_meta("item", &item.to_variant());
    dict(view, "_loot").set(id, node);
}

pub(super) fn sound(client: &Obj, kind: &StringName, item: &StringName, own: bool, at: Vector3) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    let Some(mut manager) = obj(&audio, "manager") else {
        return;
    };
    let tier = script(client, "ZzWeapons")
        .and_then(|s| dict(&s, "_by_id").get(item))
        .and_then(|v| v.try_to::<Obj>().ok())
        .map(|d| d.get("tags").to::<Array<StringName>>())
        .unwrap_or_default();
    let tier = ["sidearm", "primary", "heavy", "melee", "thrown"]
        .into_iter()
        .find(|t| tier.contains(&StringName::from(*t)))
        .unwrap_or("");
    let (gear, second) = match kind.to_string().as_str() {
        "weapon" => match tier {
            "sidearm" => ("pistol", "weapon_equip_light"),
            "melee" => ("melee", ""),
            "thrown" => ("light", ""),
            "heavy" => ("heavy", "weapon_equip_heavy"),
            _ => ("rifle", "weapon_equip"),
        },
        "ammo" => ("pistol", "weapon_reload_in"),
        "throwable" => ("melee", ""),
        "medkit" => ("tactical", ""),
        "pills" => ("light", ""),
        "defib" | "backpack" => ("tactical", "gear_heavy"),
        "bomb" => ("heavy", ""),
        _ => return,
    };
    for name in [format!("gear_{gear}"), second.to_owned()] {
        if name.is_empty() {
            continue;
        }
        let name = if own && name.starts_with("gear_") {
            format!("{name}_own")
        } else {
            name
        };
        let id = StringName::from(name.as_str());
        if crate::zz_own::says_again(&audio, &["at"]) {
            audio.call("at", vslice![id, at]);
        } else if let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
        {
            desk.bind().play_at(&id, at, 1., 1.);
        } else {
            manager.call("play_at", vslice![id, at, 1.]);
        }
    }
}

#[godot_api]
impl GSSimZzFrame {
    #[func]
    fn floor_item(
        mut view: Obj,
        id: i64,
        kind: StringName,
        weapon: StringName,
        at: Vector3,
        colour: Color,
    ) {
        item(&mut view, id, kind, weapon, at, colour);
    }
    #[func]
    fn remove_floor_item(mut view: Obj, id: i64) {
        remove(&mut view, id);
    }
    #[func]
    fn floor_added(
        id: i64,
        kind: StringName,
        mut weapon: StringName,
        at: Vector3,
        client: Obj,
        local: bool,
    ) {
        let Some(mut view) = obj(&client, "world_view") else {
            return;
        };
        let mut price = 0;
        if local
            && let Some(game) = obj(&client, "game")
            && let Some(mut loot) = obj(&game, "loot")
        {
            if crate::zz_own::says_again(&loot, &["shown"]) {
                weapon = loot.call("shown", vslice![kind, weapon]).to();
            } else if kind == "box"
                && obj(&game, "boxes").is_some()
                && obj(&game, "config").is_some_and(|c| !c.get("box_labels").booleanize())
            {
                weapon = StringName::from("unknown");
            }
            price = dict(&loot, "entries")
                .get(id)
                .and_then(|v| v.to::<VarDictionary>().get("price"))
                .map_or(0, |v| v.to());
        }
        let colour = dict(&client, "_box_colours")
            .get(&weapon)
            .map_or(Color::from_rgb(0.8, 0.6, 0.25), |v| v.to());
        item(&mut view, id, kind, weapon, at, colour);
        if local {
            Self::floor_price(id, price, view);
        }
    }
    #[func]
    fn floor_price(id: i64, price: i64, mut view: Obj) {
        if VIEW.own(&view) & 4 != 0 {
            view.call("set_loot_price", vslice![id, price]);
            return;
        }
        if price <= 0 {
            return;
        }
        let Some(mut node) = dict(&view, "_loot")
            .get(id)
            .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
        else {
            return;
        };
        node.set_meta("price", &price.to_variant());
        let mut tag = Label3D::new_alloc();
        tag.set_text(&price.to_string());
        tag.set("billboard", &1i64.to_variant());
        tag.set("no_depth_test", &true.to_variant());
        tag.set("ignore_occlusion_culling", &true.to_variant());
        tag.set("fixed_size", &true.to_variant());
        tag.set_pixel_size(0.0007);
        tag.set_font_size(40);
        tag.set_outline_size(12);
        tag.set_modulate(Color::from_rgb(1., 0.85, 0.3));
        tag.set_position(Vector3::UP * 0.7);
        node.add_child(&tag);
    }
    #[func]
    fn floor_removed(id: i64, _by: StringName, mut view: Obj) {
        remove(&mut view, id);
    }
    #[func]
    fn floor_taken(id: i64, by: i64, client: Obj) {
        let Some(mut view) = obj(&client, "world_view") else {
            return;
        };
        if by != 0
            && let Some(node) = dict(&view, "_loot")
                .get(id)
                .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
            && node.is_instance_valid()
        {
            let kind = node.get_meta("kind").to::<StringName>();
            let own = client.get("_watch_id").to::<i64>() == by;
            if !(own && matches!(kind.to_string().as_str(), "weapon" | "ammo" | "throwable")) {
                sound(
                    &client,
                    &kind,
                    &node.get_meta("item").to(),
                    own,
                    node.get_global_position(),
                );
            }
        }
        remove(&mut view, id);
    }
    #[func]
    fn floor_moved(rows: godot::builtin::AnyArray, mut view: Obj) {
        if VIEW.own(&view) & 8 != 0 {
            view.call("move_loot_many", vslice![rows]);
            return;
        }
        if let Some(mut scene) = scene(&view) {
            scene.bind_mut().move_loot(dict(&view, "_loot"), rows);
        }
    }
}
