//! Radar map uniforms follow the eye every frame. Dot positions are sampled
//! at 65 Hz, with the last buffer rotated between samples.
use super::glance::radar::GSSimFcRadarNode;
use super::*;
use crate::hud_widgets::GSSimHudNode;
use crate::radar::GSSimRadar;
use godot::classes::{MultiMeshInstance2D, Node2D, ShaderMaterial, Time};
static RADAR: Stock = Stock::new("fc_hud_radar.gd", &["present", "_read_dots", "dim_under"]);
static RULES: Stock = Stock::new("fc_game_combat.gd", &["rule"]);
static MAP: Stock = Stock::new("fc_hud_radar_map.gd", &["sync", "set_uniform"]);
static DOTS: Stock = Stock::new("fc_hud_radar_dots.gd", &["frame", "clear"]);
fn sync(mesh: &mut Obj, map: Option<&Obj>) -> bool {
    if MAP.own(mesh) & 1 != 0 {
        return mesh.call("sync", vslice![map.cloned()]).booleanize();
    }
    let root = map.and_then(|map| obj(map, "collision_root"));
    if mesh.get("_built_map") == map.cloned().to_variant()
        && mesh.get("_built_root") == root.to_variant()
    {
        return false;
    }
    mesh.set("_built_map", &map.cloned().to_variant());
    mesh.set("_built_root", &root.to_variant());
    for field in ["_fill", "_lines"] {
        if let Some(mut part) = obj(mesh, field) {
            part.set("mesh", &Variant::nil());
        }
    }
    if let Some(map) = map
        && obj(mesh, "_native").is_some()
    {
        build(mesh, map, root);
    }
    true
}
fn uniforms(mesh: &mut Obj, eye: Vector3, up: f64, ppm: f64) {
    let entries = [
        ("eye", Vector2::new(eye.x, eye.z).to_variant()),
        ("feet", eye.y.to_variant()),
        ("yaw", up.to_variant()),
        ("ppm", ppm.to_variant()),
    ];
    if MAP.own(mesh) & 2 != 0 {
        for (name, value) in entries {
            mesh.call("set_uniform", vslice![StringName::from(name), value]);
        }
        return;
    }
    for key in ["_fill", "_lines"] {
        if let Some(part) = obj(mesh, key)
            && let Ok(mut mat) = part.get("material").try_to::<Gd<ShaderMaterial>>()
        {
            for (name, value) in &entries {
                mat.set_shader_parameter(*name, value);
            }
        }
    }
}
fn rule(game: &Obj, key: &str, fallback: f64) -> f64 {
    if RULES.own(game) != 0 {
        return game.clone().call("rule", vslice![key]).to();
    }
    game.get("movement_rules")
        .to::<AnyDictionary>()
        .get(key)
        .map_or(fallback, |v| crate::game_frame::float(&v))
}
pub(super) fn present(radar: &mut Gd<Control>, frame: &Frame) {
    if RADAR.own(radar) & 1 != 0 {
        radar.call("present", vslice![frame.game, frame.player]);
        return;
    }
    let Some(mut game) = frame
        .game
        .clone()
        .filter(|game| flag(&radar.clone().upcast(), "wanted") && rule(game, "radar", 1.) != 0.)
    else {
        radar.set_visible(false);
        return;
    };
    let Some(player) = &frame.player else {
        radar.set_visible(false);
        return;
    };
    let Some(camera) = radar
        .get_viewport()
        .and_then(|viewport| viewport.get_camera_3d())
    else {
        radar.set_visible(false);
        return;
    };
    radar.set_visible(true);
    let Some(mut mesh) = obj(&radar.clone().upcast(), "_map") else {
        return;
    };
    let Some(mut dots) = obj(&radar.clone().upcast(), "dots") else {
        return;
    };
    let map = obj(&game, "map");
    let native = dots.get("_native").try_to::<Gd<GSSimRadar>>().ok();
    if sync(&mut mesh, map.as_ref()) {
        if DOTS.own(&dots) & 2 != 0 {
            dots.call("clear", &[]);
        } else {
            if let Some(mut native) = native.clone() {
                native.bind_mut().clear();
            }
            dots.set("count", &0i64.to_variant());
        }
        radar.set("_dots_due", &0.0f64.to_variant());
    }
    let forward = -camera.get_global_transform().basis.col_c();
    let facing = f64::from((-forward.x).atan2(-forward.z));
    let up = if flag(&radar.clone().upcast(), "rotate_map") {
        facing
    } else {
        0.
    };
    let eye = obj(player, "controller")
        .and_then(|controller| obj(&controller, "state"))
        .filter(|_| frame.alive)
        .map_or_else(
            || camera.get_global_position() - Vector3::UP * 1.6,
            |state| state.get("position").to(),
        );
    let half = radar.get_size() * 0.5;
    let circle = radar.get("shape").stringify() == "circle";
    let reach = rule(&game, "radar_range", 30.);
    let reach = if reach <= 0. {
        map.as_ref().map_or(32., |map| num(map, "extent")) * 2.
    } else {
        reach
    };
    let ppm = f64::from(half.x.max(half.y) - 10.) * num(&radar.clone().upcast(), "zoom") / reach;
    let buildings = map.is_some() && rule(&game, "radar_buildings", 1.) != 0.;
    mesh.set("visible", &buildings.to_variant());
    if buildings {
        uniforms(&mut mesh, eye, up, ppm);
    }
    if let Ok(mut arrow) = radar.get("_arrow").try_to::<Gd<Node2D>>() {
        arrow.set_rotation((up - facing) as f32);
    }
    if let Ok(mut north) = radar.get("_north").try_to::<Gd<Node2D>>() {
        let dir = Vector2::UP.rotated(up as f32);
        let shift = if half.x <= 10. {
            Vector2::ZERO
        } else if circle {
            dir * (half.x - 10.)
        } else {
            let at = dir * (half.x + half.y);
            let scale = (at.x.abs() / (half.x - 10.).max(1.))
                .max(at.y.abs() / (half.y - 10.).max(1.))
                .max(1.);
            at / scale
        };
        north.set_position(half + shift);
    }
    let Ok(mut instance) = radar.get("_dots").try_to::<Gd<MultiMeshInstance2D>>() else {
        return;
    };
    let now = Time::singleton().get_ticks_usec() as f64 / 1_000_000.;
    if now < num(&radar.clone().upcast(), "_dots_due") {
        instance.set_rotation((up - num(&radar.clone().upcast(), "_dots_up")) as f32);
        return;
    }
    radar.set("_dots_due", &(now + 1. / 65.).to_variant());
    radar.set("_dots_up", &up.to_variant());
    instance.set_rotation(0.);
    if RADAR.own(radar) & 2 != 0 {
        radar.call("_read_dots", vslice![game, *player, eye, up, ppm, now]);
        return;
    }
    let enemy = radar.get("_enemy_colour").to::<Color>();
    let sided = mode(&game).is_some_and(|mode| crate::fc_tick::who::team_mode(&mode));
    let view = PackedFloat64Array::from(
        &[
            now,
            eye.x as f64,
            eye.y as f64,
            eye.z as f64,
            up,
            ppm,
            half.x as f64,
            half.y as f64,
            i64::from(circle) as f64,
            whole(player, "player_id") as f64,
            whole(player, "team") as f64,
            i64::from(sided) as f64,
            rule(&game, "radar_team", 1.),
            rule(&game, "radar_enemy", 1.),
            rule(&game, "radar_always", 0.),
            rule(&game, "radar_shot_time", 2.5),
            rule(&game, "radar_shot_fade", 0.75),
            rule(&game, "radar_floor_height", 2.5),
            rule(&game, "radar_floor_alpha", 0.35),
            10.,
            0.20,
            0.66,
            1.,
            enemy.r as f64,
            enemy.g as f64,
            enemy.b as f64,
            16.,
        ][..],
    );
    radar.set("_view", &view.to_variant());
    let silent = radar.get("_silent").to::<PackedStringArray>();
    let players = crate::fc_tick::who::players(&mut game);
    let buffer = if DOTS.own(&dots) & 1 != 0 {
        dots.call("frame", vslice![players, view, silent])
            .to::<PackedFloat32Array>()
    } else if let Some(mut native) = native {
        let mut radar = native.bind_mut();
        let data = radar.frame(players.to(), view, silent);
        dots.set("count", &radar.count().to_variant());
        data
    } else {
        PackedFloat32Array::new()
    };
    let Some(mut multimesh) = instance.get_multimesh() else {
        return;
    };
    let room = (buffer.len() / 16) as i32;
    if multimesh.get_instance_count() != room {
        multimesh.set_instance_count(room);
    }
    if room > 0 {
        multimesh.set_buffer(&buffer);
    }
    multimesh.set_visible_instance_count(whole(&dots, "count") as i32);
}
fn anchor(piece: &mut Gd<Control>, preset: i64, at: Vector2, size: Vector2) {
    piece.call("set_anchors_preset", vslice![preset]);
    for (key, value) in [
        ("offset_left", at.x),
        ("offset_right", at.x + size.x),
        ("offset_top", at.y),
        ("offset_bottom", at.y + size.y),
    ] {
        piece.set(key, &value.to_variant());
    }
}

pub(super) fn arrange(hud: &mut Obj, radar: &mut Gd<Control>) {
    if BUILD.own(hud) & 1 != 0 {
        hud.call("arrange_around_radar", &[]);
        return;
    }
    let visible = radar.is_visible();
    hud.set("_around_radar", &visible.to_variant());
    let frame = hud
        .get("size")
        .to::<Vector2>()
        .coord_max(Vector2::new(1280., 720.));
    let height = num(&radar.clone().upcast(), "height") as f32;
    let width = if radar.get("shape").stringify() == "rectangle" {
        (height * 1.5).round()
    } else {
        height
    };
    let scale = 1f32
        .min((frame.x * 0.5 - 210.) / width)
        .min((frame.y * 0.5 - 55.) / height);
    let wide = (Vector2::new(width, height) * scale).round();
    let corner = radar.get("corner").to_string();
    let mut room = frame - wide;
    if corner == "bottom_right" {
        room.x -= 180.;
    }
    if corner == "bottom_left" {
        room.y -= 122.;
    }
    let delta = radar
        .get("offset")
        .to::<Vector2>()
        .coord_max(Vector2::ZERO)
        .coord_min(room.coord_max(Vector2::ZERO));
    let (preset, at) = match corner.as_str() {
        "top_left" => (0, delta),
        "bottom_left" => (2, Vector2::new(delta.x, -wide.y - 122. - delta.y)),
        "bottom_right" => (3, Vector2::new(-wide.x - 180. - delta.x, -wide.y - delta.y)),
        _ => (1, Vector2::new(-wide.x - delta.x, delta.y)),
    };
    anchor(radar, preset, at, wide);
    restyle(radar);
    let left = visible && corner == "top_right";
    let mut below = 0.;
    if let Some(mut feed) = child(hud, "feed") {
        feed.set("align_left", &left.to_variant());
        anchor(
            &mut feed,
            if left { 0 } else { 1 },
            Vector2::new(if left { 0. } else { -470. }, 0.),
            Vector2::new(460., 170.),
        );
        if left {
            below = 31. * whole(&feed.clone().upcast(), "max_lines") as f32;
        }
        feed.queue_redraw();
    }
    let hints = corner == "top_left"
        || (corner == "bottom_left" && frame.y - 122. - delta.y - wide.y < frame.y * 0.5 + 26.);
    let beside = if visible && hints {
        delta.x + wide.x + 10.
    } else {
        0.
    };
    let shift = Vector2::new(if corner == "top_left" { beside } else { 0. }, below);
    hud.set("_points_shift", &shift.to_variant());
    if let Some(mut hints) = child(hud, "hints") {
        anchor(
            &mut hints,
            4,
            Vector2::new(beside.max(62.), -170.),
            Vector2::new(200., 196.),
        );
    }
    static PLACE: Stock = Stock::new("fc_hud.gd", &["_place_points"]);
    if PLACE.own(hud) != 0 {
        hud.call("_place_points", &[]);
        return;
    }
    for (key, y) in [("points_label", 8.), ("app_points_label", 34.)] {
        if let Some(mut label) = child(hud, key) {
            label.set("offset_left", &(8. + shift.x).to_variant());
            label.set("offset_top", &(y + shift.y).to_variant());
        }
    }
}
fn restyle(radar: &mut Gd<Control>) {
    static STYLE: Stock = Stock::new("fc_hud_radar.gd", &["restyle"]);
    if STYLE.own(radar) != 0 {
        radar.call("restyle", &[]);
        return;
    }
    let size = radar.get_size();
    let half = size * 0.5;
    radar.set("_dots_due", &0f64.to_variant());
    if let Some(mut rings) = child(&radar.clone().upcast(), "_rings") {
        rings.set("size", &size.to_variant());
        rings.queue_redraw();
    }
    for (key, at) in [
        ("_dots", half),
        ("_arrow", half),
        ("_north", Vector2::new(half.x, 10.)),
    ] {
        if let Some(mut layer) = obj(&radar.clone().upcast(), key) {
            layer.set("position", &at.to_variant());
            if key != "_dots" {
                layer.call("queue_redraw", &[]);
            } else if let Some(mut mat) = obj(&layer, "material") {
                mat.call(
                    "set_shader_parameter",
                    vslice![
                        StringName::from("ink"),
                        crate::hud_piece::ink::theme(radar, "ink")
                    ],
                );
            }
        }
    }
    if let Some(mut mesh) = obj(&radar.clone().upcast(), "_map") {
        let rect = Rect2::new(Vector2::ZERO, size);
        let ink = crate::hud_piece::ink::theme(radar, "text");
        let mut entries = vec![
            ("half_size", half.to_variant()),
            (
                "circle",
                (radar.get("shape").stringify() == "circle").to_variant(),
            ),
        ];
        for (key, alpha) in [
            ("wall_colour", 0.34),
            ("floor_colour", 0.08),
            ("line_colour", 0.62),
        ] {
            entries.push((
                key,
                Color::from_rgba(ink.r, ink.g, ink.b, alpha).to_variant(),
            ));
        }
        if MAP.own(&mesh) & 2 != 0 {
            for (key, val) in &entries {
                mesh.call("set_uniform", vslice![StringName::from(*key), *val]);
            }
        }
        for key in ["_fill", "_lines"] {
            if let Some(mut part) = obj(&mesh, key) {
                let canvas = part.call("get_canvas_item", &[]);
                godot::classes::RenderingServer::singleton()
                    .call("canvas_item_set_custom_rect", vslice![canvas, true, rect]);
                if MAP.own(&mesh) & 2 == 0
                    && let Some(mut mat) = obj(&part, "material")
                {
                    for (key, val) in &entries {
                        mat.call(
                            "set_shader_parameter",
                            vslice![StringName::from(*key), *val],
                        );
                    }
                }
            }
        }
    }
    radar.queue_redraw();
}
fn build(mesh: &mut Obj, map: &Obj, root: Option<Obj>) {
    static BUILD_MAP: Stock = Stock::new("fc_hud_radar_map.gd", &["_build", "_show", "_surface"]);
    static MAP_TYPE: Stock = Stock::new("fc_map.gd", &["is_imported"]);
    if BUILD_MAP.own(mesh) != 0 {
        mesh.call("_build", vslice![*map, root]);
        return;
    }
    let imported = if MAP_TYPE.own(map) != 0 {
        map.clone().call("is_imported", &[]).booleanize()
    } else {
        !map.get("manifest_path").stringify().is_empty()
    };
    let mut boxes = PackedVector3Array::new();
    if !imported {
        for raw in map.get("boxes").to::<AnyArray>().iter_shared() {
            let block = raw.to::<Aabb>();
            boxes.push(block.position);
            boxes.push(block.size);
        }
    }
    let root = root
        .and_then(|o| o.try_cast::<Node>().ok())
        .filter(|node| imported && node.is_inside_tree());
    let Ok(native) = mesh.get("_native").try_to::<Gd<GSSimRadar>>() else {
        return;
    };
    let made = native.bind().map_mesh(root, boxes);
    for (name, kind, index) in [("_fill", 3i64, 2), ("_lines", 1i64, 3)] {
        let Some(mut part) = obj(mesh, name) else {
            continue;
        };
        if made.at(index).to::<PackedInt32Array>().is_empty() {
            continue;
        }
        let mut arrays = VarArray::new();
        arrays.resize(13, &Variant::nil());
        arrays.set(0, &made.at(0));
        arrays.set(4, &made.at(1));
        arrays.set(12, &made.at(index));
        let mut surface = godot::classes::ArrayMesh::new_gd();
        surface.call("add_surface_from_arrays", vslice![kind, arrays]);
        part.set("mesh", &surface.to_variant());
    }
}
#[godot_api(secondary)]
impl GSSimFcRadarNode {
    #[func(gd_self)]
    fn restyle(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "restyle");
        restyle(&mut this.upcast());
    }
    /// Builds `mesh`'s floor and lines from `map` and its imported `root`.
    #[func]
    fn build_map(mut mesh: Obj, map: Obj, root: Option<Obj>) {
        build(&mut mesh, &map, root);
    }
}
#[godot_api(secondary)]
impl GSSimHudNode {
    #[func(gd_self)]
    fn arrange_around_radar(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "arrange_around_radar");
        let mut hud = this.upcast::<Object>();
        if let Some(mut radar) = child(&hud, "radar") {
            arrange(&mut hud, &mut radar);
        }
    }
}
