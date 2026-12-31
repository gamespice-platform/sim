//! Radar map uniforms follow the eye every frame. Dot positions are sampled
//! at 65 Hz, with the last buffer rotated between samples.
use super::*;
use crate::radar::GSSimRadar;
use godot::classes::{MultiMeshInstance2D, Node2D, ShaderMaterial, Time};
static RADAR: Stock = Stock::new("fc_hud_radar.gd", &["present", "_read_dots", "dim_under"]);
static RULES: Stock = Stock::new("fc_game_combat.gd", &["rule"]);
static MAP: Stock = Stock::new("fc_hud_radar_map.gd", &["sync", "set_uniform"]);
static DOTS: Stock = Stock::new("fc_hud_radar_dots.gd", &["frame", "clear"]);
fn sync(mesh: &mut Obj, map: Option<&Obj>) -> bool {
    if MAP.own(mesh) & 1 != 0 {
        return mesh.call("sync", vslice![map]).booleanize();
    }
    let root = map.and_then(|map| obj(map, "collision_root"));
    if mesh.get("_built_map") == map.to_variant() && mesh.get("_built_root") == root.to_variant() {
        return false;
    }
    mesh.set("_built_map", &map.to_variant());
    mesh.set("_built_root", &root.to_variant());
    for field in ["_fill", "_lines"] {
        if let Some(mut part) = obj(mesh, field) {
            part.set("mesh", &Variant::nil());
        }
    }
    if let Some(map) = map
        && obj(mesh, "_native").is_some()
    {
        mesh.call("_build", vslice![map, root]);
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
        .filter(|game| flag(radar.upcast_ref(), "wanted") && rule(game, "radar", 1.) != 0.)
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
    let Some(mut mesh) = obj(radar.upcast_ref(), "_map") else {
        return;
    };
    let Some(mut dots) = obj(radar.upcast_ref(), "dots") else {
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
    let up = if flag(radar.upcast_ref(), "rotate_map") {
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
    let ppm = f64::from(half.x.max(half.y) - 10.) * num(radar.upcast_ref(), "zoom") / reach;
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
    if now < num(radar.upcast_ref(), "_dots_due") {
        instance.set_rotation((up - num(radar.upcast_ref(), "_dots_up")) as f32);
        return;
    }
    radar.set("_dots_due", &(now + 1. / 65.).to_variant());
    radar.set("_dots_up", &up.to_variant());
    instance.set_rotation(0.);
    if RADAR.own(radar) & 2 != 0 {
        radar.call("_read_dots", vslice![game, player, eye, up, ppm, now]);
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
