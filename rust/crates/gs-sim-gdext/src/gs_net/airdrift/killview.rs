//! Capture living players' eyes before checking whether a pending kill has enough
//! samples to make a clip. A held respawn is released by the server's collect call.
use super::{Obj, flag, obj, whole};
use crate::airdrift_port::kits::Kits;
use crate::game_frame::num;
use crate::killview::{AUX, GSSimKillViewEyes};
use crate::stock::Stock;
use godot::prelude::*;
use std::f32::consts::PI;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimAirdriftKillView {}

fn eyes(host: &Obj) -> VarArray {
    let mut eyes = VarArray::new();
    let Some(game) = obj(host, "_game") else {
        return eyes;
    };
    let Some(mut kits) = obj(&game, "combat").map(Kits::of) else {
        return eyes;
    };
    let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
        return eyes;
    };
    for (id, value) in players.iter_shared() {
        let Ok(mut player) = value.try_to::<Obj>() else {
            continue;
        };
        let Some(controller) = obj(&player, "controller") else {
            continue;
        };
        let Some(health) = kits.health(&id) else {
            continue;
        };
        if !flag(&health, "alive") {
            continue;
        }
        let Some(state) = obj(&controller, "state") else {
            continue;
        };
        let yaw = crate::fps_state::value::<f64>(&state, "yaw") as f32 * PI / 180.;
        let pitch = num(&state, "pitch") as f32 * PI / 180.;
        let basis = Basis::from_euler(
            godot::builtin::EulerOrder::YXZ,
            Vector3::new(pitch, yaw, 0.0),
        );
        let origin = if let Some(tunables) =
            obj(&controller, "motor").and_then(|motor| obj(&motor, "tunables"))
        {
            let stand = num(&tunables, "stand_height");
            let crouch = num(&tunables, "crouch_height");
            let height = stand + (crouch - stand) * num(&state, "crouch").clamp(0., 1.);
            let at = state
                .get("position")
                .try_to::<Vector3>()
                .unwrap_or_default();
            at + Vector3::UP * (height - num(&tunables, "radius") * 0.5) as f32
        } else {
            player
                .call("eye_position", &[])
                .try_to()
                .unwrap_or_default()
        };
        let mut aux = PackedFloat32Array::new();
        aux.resize(AUX);
        let held = player.get("held_weapon").stringify();
        if !held.is_empty() {
            aux[0] = (godot::global::hash(&held.to_variant()) & 0xff_ffff) as f32;
        }
        let mut row = VarDictionary::new();
        row.set("id", kits.entity(&id));
        row.set("transform", Transform3D::new(basis, origin));
        row.set("aux", &aux);
        eyes.push(&row.to_variant());
    }
    eyes
}

pub(crate) fn collect(host: &Obj, tick: i64) -> AnyArray {
    let out = crate::any_dict::no_array();
    let (Some(game), Some(mut server)) = (obj(host, "_game"), obj(host, "server")) else {
        return out;
    };
    let now = tick as f64 / whole(&game, "tick_rate").max(1) as f64;
    let Some(ring) = obj(&server, "ring") else {
        return out;
    };
    static SERVER: Stock = Stock::new("gs_killview_server.gd", &["record", "collect"]);
    if let Ok(native) = server.get("_eyes").try_to::<Gd<GSSimKillViewEyes>>()
        && SERVER.own(&server) & 1 == 0
        && let Ok(ring) = ring.clone().try_cast::<RefCounted>()
    {
        if obj(&server, "rules").is_some_and(|rules| flag(&rules, "enabled")) {
            server.set("_now", &now.to_variant());
            let fov = num(&server, "default_fov");
            let rows = eyes(host);
            native
                .bind()
                .record(ring, now, rows.upcast_any_array(), fov, 0);
        }
    } else {
        server.call("record", &[now.to_variant()]);
    }
    if SERVER.own(&server) & 2 == 0
        && let Ok(pending) = ring.get("_pending").try_to::<AnyArray>()
    {
        let post = obj(&ring, "rules").map_or(0.0, |rules| num(&rules, "post_seconds"));
        if !pending.iter_shared().any(|row| {
            row.try_to::<AnyDictionary>()
                .ok()
                .and_then(|kill| kill.get("time"))
                .is_none_or(|start| {
                    let start = start.try_to_relaxed::<f64>().unwrap_or_default();
                    now >= start + post
                })
        }) {
            return out;
        }
    }
    let Ok(clips) = server
        .call("collect", &[now.to_variant(), tick.to_variant()])
        .try_to::<AnyArray>()
    else {
        return out;
    };
    clips
}

pub(super) fn turn(host: Obj, tick: i64) -> VarArray {
    let mut out = VarArray::new();
    let clips = collect(&host, tick);
    if clips.is_empty() {
        return out;
    }
    let Some(game) = obj(&host, "_game") else {
        return out;
    };
    let (Some(combat), Some(mut packer)) = (obj(&game, "combat"), obj(&host, "Clip")) else {
        return out;
    };
    let mut kits = Kits::of(combat);
    for ready in clips.iter_shared() {
        let Some(clip) = ready.try_to::<AnyDictionary>().ok() else {
            continue;
        };
        let field = |name: &str| clip.get(name).unwrap_or_default();
        let victim = kits.player(field("victim").try_to().unwrap_or_default());
        if victim.is_empty() {
            continue;
        }
        let mut row = VarDictionary::new();
        row.set("player", &victim);
        row.set(
            "body",
            &packer.call(
                "pack",
                &[field("clip"), field("info"), 15000i64.to_variant()],
            ),
        );
        out.push(&row.to_variant());
    }
    out
}

#[godot_api]
impl GSSimAirdriftKillView {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, tick_number: i64) -> VarArray {
        turn(this.upcast(), tick_number)
    }
    #[func(gd_self)]
    fn _eyes(this: Gd<Self>) -> VarArray {
        eyes(&this.upcast())
    }
}
