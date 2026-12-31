//! Somebody fired: the shooter's arm, the bang, a tracer from the gun to where the shot stopped and the blood
//! behind whoever it hit.

use godot::classes::base_material_3d::{ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{BoxMesh, MeshInstance3D, Script, StandardMaterial3D};
use godot::prelude::*;
use godot::tools::try_load;
use std::cell::RefCell;
use std::collections::HashMap;

use super::client_effects::sound;
use super::client_frame::GSSimMmClient;
use crate::game_frame::obj;
use crate::net_glue::flag;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Metres of a shot too short to draw.
const SHORTEST: f32 = 0.05;
/// Seconds a tracer takes to fade.
const FADE: f64 = 0.2;

/// A thin bright box from `from` to `to` that fades in a fifth of a second.
fn tracer(game: &Obj, from: Vector3, to: Vector3, hit: bool) {
    let long = from.distance_to(to);
    if long < SHORTEST {
        return;
    }
    let Ok(mut world) = game.clone().try_cast::<Node>() else {
        return;
    };
    let mut material = StandardMaterial3D::new_gd();
    material.set_shading_mode(ShadingMode::UNSHADED);
    material.set_transparency(Transparency::ALPHA);
    material.set_albedo(if hit {
        Color::from_rgba(1.0, 0.35, 0.25, 0.9)
    } else {
        Color::from_rgba(1.0, 0.92, 0.6, 0.9)
    });
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(Vector3::new(0.025, 0.025, long));
    mesh.set_material(&material);
    let mut line = MeshInstance3D::new_alloc();
    line.set_name("Tracer");
    line.set_mesh(&mesh);
    line.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    world.add_child(&line);
    let up = if ((to - from) / long).y.abs() < 0.99 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    line.look_at_from_position_ex((from + to) * 0.5, to)
        .up(up)
        .done();
    let Some(mut fade) = line.create_tween() else {
        return;
    };
    fade.tween_property(&material, "albedo_color:a", &0.0.to_variant(), FADE);
    fade.tween_callback(&line.callable("queue_free"));
}

fn swing(who: &Obj) {
    let Some(figure) = obj(who, "figure") else {
        return;
    };
    let Some(mut person) = obj(&figure, "person") else {
        return;
    };
    let clip = StringName::from(if figure.get("armed").to::<i64>() == 1 {
        "stab"
    } else {
        ""
    });
    #[cfg(feature = "figure")]
    crate::figure_strike::swing(&mut person, clip);
    #[cfg(not(feature = "figure"))]
    person.call("swing", &[clip.to_variant()]);
}

fn fired(host: &Obj, session: i64, from: Vector3, to: Vector3, hit: bool) {
    let mine = host.get("_watch_id").try_to::<i64>().is_ok_and(|id| id == session);
    let game = obj(host, "game");
    let who = if mine && obj(host, "player").is_some() {
        obj(host, "player")
    } else {
        game.as_ref()
            .and_then(|game| game.get("players").try_to::<VarDictionary>().ok())
            .and_then(|all| all.get(StringName::from(&format!("u{session}"))))
            .and_then(|who| who.try_to::<Obj>().ok())
    };
    if let Some(who) = who {
        swing(&who);
    }
    if let Some(mut audio) = obj(host, "audio") {
        if mine {
            sound(&mut audio, "gunshot_near", None);
        } else {
            sound(&mut audio, "gunshot", Some(from));
        }
    }
    let Some(game) = game.filter(|game| flag(game, "draw_world")) else {
        return;
    };
    tracer(&game, from, to, hit);
    if hit && let Some(mut blood) = obj(host, "blood") {
        blood.call(
            "splat_behind",
            &[
                from.to_variant(),
                to.to_variant(),
                3.0.to_variant(),
                0.8.to_variant(),
            ],
        );
    }
}

static PLAYER: Stock = Stock::new("mm_player.gd", &[]);

thread_local! {
    /// Weapon id to gear class: it does not change in a process.
    static GEAR: RefCell<HashMap<StringName, StringName>> = RefCell::default();
}

/// `GSAudioStock.gear_of_weapon`, asked once a weapon.
fn gear(id: &StringName) -> StringName {
    if let Some(found) = GEAR.with_borrow(|known| known.get(id).cloned()) {
        return found;
    }
    let found = try_load::<Script>("res://addons/gs_audio/core/gs_audio_stock.gd")
        .ok()
        .map(|mut stock| stock.call("gear_of_weapon", vslice![id]).stringify())
        .unwrap_or_default();
    let found = StringName::from(&found);
    GEAR.with_borrow_mut(|known| known.insert(id.clone(), found.clone()));
    found
}

#[godot_api(secondary)]
impl GSSimMmClient {
    /// `GSAudioFootsteps.gear_of`, bound to the footsteps' instance id: what rattles as this body steps. Only the
    /// player's own weapon: a drawn weapon heard on somebody else would name the murderer.
    #[func]
    fn step_gear(body: Variant, steps: i64) -> StringName {
        let mine = body
            .try_to::<Obj>()
            .ok()
            .filter(|body| PLAYER.extends(body) && flag(body, "weapon_drawn"))
            .filter(|body| {
                InstanceId::try_from_i64(steps)
                    .and_then(|id| Gd::<Object>::try_from_instance_id(id).ok())
                    .and_then(|steps| obj(&steps, "local_body"))
                    .is_some_and(|own| own == *body)
            });
        mine.map_or_else(StringName::default, |body| {
            gear(&StringName::from(&body.get("weapon_id").stringify()))
        })
    }
}

#[godot_api(secondary)]
impl GSSimMmClient {
    /// The SHOT event, solo and connected alike.
    #[func(gd_self)]
    fn _on_shot(this: Gd<Self>, session_id: i64, from: Vector3, to: Vector3, hit: bool) {
        crate::calls::hit("GSSimMmClient._on_shot");
        fired(&this.upcast(), session_id, from, to, hit);
    }
}
