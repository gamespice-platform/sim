//! Replay a body's fire count and its fall, undoing only the things this playback changed.
use super::{GSSimFcKillcamLog, object};
use crate::fc_client::{figure::stock, held::GSSimFcHeld};
use crate::fc_tick::{global, weapon_names::GSSimFcWeaponNames, who};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D, Time};
use godot::prelude::*;

type Obj = Gd<Object>;
const SEQ: &str = "killcam_seen_seq";
const ALIVE: &str = "killcam_seen_alive";
const FALL: &str = "killcam_ragdoll";
const HIDDEN: &str = "killcam_hidden_ragdolls";
static PLAYER: Stock = Stock::new("fc_player.gd", &["replay_gun", "replay_gun_over"]);
static SHOTS: Stock = Stock::new("fc_killcam_shots.gd", &["take", "play_shot", "_build_fx"]);

#[godot_api(secondary)]
impl GSSimFcKillcamLog {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn replay_event(
        &self,
        player: Obj,
        a: AnyArray,
        b: AnyArray,
        alpha: f64,
        victim: bool,
        host: Obj,
        yard_fn: Callable,
        shots: Option<Obj>,
    ) {
        let time = host
            .get("_again")
            .to::<AnyArray>()
            .get(0)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get("time"))
            .map_or(-1.0, |time| time.to::<f64>());
        let yard = if yard_fn.is_valid() {
            yard_fn.call(&[])
        } else {
            Variant::nil()
        };
        let age = if time >= 0.0 {
            object(&host, "buffer")
                .and_then(|b| {
                    b.get("_ring")
                        .try_to::<Gd<crate::killcam_stage::GSSimKillcamRing>>()
                        .ok()
                })
                .map_or(-1.0, |ring| ring.bind().newest() - time)
        } else {
            -1.0
        };
        Self::replay_row(player, a, b, alpha, victim, yard, shots, time, age);
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn replay_row(
        mut player: Obj,
        a: AnyArray,
        b: AnyArray,
        alpha: f64,
        victim: bool,
        yard: Variant,
        shots: Option<Obj>,
        at: f64,
        ago: f64,
    ) {
        let row = if alpha >= 0.5 { &b } else { &a };
        let Some(life) = row.get(3) else { return };
        let alive = life.booleanize();
        let body = object(&player, "body_mesh").and_then(|body| body.try_cast::<Node3D>().ok());
        if row.len() > 5 && PLAYER.extends(&player) {
            if alive && body.as_ref().is_some_and(|body| body.is_visible()) {
                if let Some(id) = weapon(row.at(5).to::<f64>()) {
                    gun(&mut player, id);
                }
            } else if player.get("replaying_gun").booleanize()
                && let Some(mut held) = object(&player, "held")
            {
                held.set("visible", &false.to_variant());
            }
        }
        if row.len() > 8 {
            fire(&mut player, body.as_ref(), row, shots, at);
        }
        let was = player.get_meta_ex(ALIVE).default(&life).done().booleanize();
        player.set_meta(ALIVE, &life);
        let Ok(yard) = yard.try_to::<Obj>() else {
            return;
        };
        static YARD: Stock = Stock::new("gs_player_ragdolls.gd", &["live"]);
        if !YARD.extends(&yard) {
            return;
        }
        if victim && ago >= 0.0 && !player.has_meta(HIDDEN) {
            hide(
                &mut player,
                &yard,
                Time::singleton().get_ticks_msec() as i64 - (ago * 1000.0) as i64,
            );
        }
        if was
            && !alive
            && !player.has_meta(FALL)
            && let Some(mut body) = body
        {
            fall(&mut player, &mut body, &a, &b, alpha, &yard);
        }
    }

    #[func]
    fn play_shot(mut shots: Obj, shot: VarDictionary, player: Obj, kind: i64) {
        let Some(mut host) = object(&shots, "parent").and_then(|host| host.try_cast::<Node>().ok())
        else {
            return;
        };
        if !host.is_inside_tree() {
            return;
        }
        let Some(mut fx) = object(&shots, "fx").or_else(|| {
            let mut model = global("AwShotFx")?
                .call("new", &[])
                .try_to::<Gd<Node3D>>()
                .ok()?;
            model.set_name("KillcamShotFx");
            shots.set("fx", &model.to_variant());
            host.add_child(&model);
            Some(model.upcast())
        }) else {
            return;
        };
        static FX: Stock = Stock::new("aw_shot_fx.gd", &["exclude_carrier", "play_remote"]);
        let hooks = FX.own(&fx);
        if hooks & 1 != 0 || !FX.extends(&fx) {
            fx.call("exclude_carrier", vslice![player]);
        } else if let Ok(node) = player.clone().try_cast::<Node>() {
            let mut exclude = fx.get("exclude").to::<Array<Rid>>();
            exclude.clear();
            crate::gs_weapon::aw_hold::bodies(&node, 0, &mut exclude);
        }
        let held = object(&player, "held");
        if let Some(held) = &held {
            fx.set("sounds", &held.get("sounds"));
        }
        let id = held
            .filter(|h| h.has_method("equipped"))
            .map_or_else(|| StringName::from("rifle"), |h| stock::equipped(&h).to());
        let direction = shot.at("dir").to::<Vector3>();
        let up = if direction.y.abs() < 0.99 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let muzzle = Transform3D::new(
            Basis::looking_at_ex(direction).up(up).done(),
            shot.at("origin").to(),
        );
        if hooks & 2 != 0 || !FX.extends(&fx) {
            fx.call("play_remote", vslice![kind, muzzle, direction, id]);
        } else if let Ok(frame) = fx
            .get("_frame")
            .try_to::<Gd<crate::shot_frame::GSSimShotFrame>>()
            && let Ok(fx) = fx.try_cast::<Node3D>()
        {
            crate::shot_frame::GSSimShotFrame::use_seen(
                frame,
                fx,
                kind,
                muzzle,
                direction,
                id,
                0.0,
                Callable::invalid(),
            );
        }
    }

    #[func]
    fn restore_body(mut player: Obj, saved: AnyArray, mut placed: VarDictionary) {
        placed.remove(player.instance_id().to_i64());
        if PLAYER.extends(&player) {
            if PLAYER.own(&player) & 2 != 0 {
                player.call("replay_gun_over", &[]);
            } else if let Some(held) = side() {
                held.bind().replay_gun_over(player.clone());
            }
        }
        if player.has_meta(FALL)
            && let Ok(mut made) = player.get_meta(FALL).try_to::<Gd<Node>>()
        {
            made.queue_free();
        }
        if player.has_meta(HIDDEN)
            && let Ok(hidden) = player.get_meta(HIDDEN).try_to::<AnyArray>()
        {
            for mut old in hidden
                .iter_shared()
                .filter_map(|v| v.try_to::<Gd<Node3D>>().ok())
            {
                old.set_visible(true);
            }
        }
        for key in [SEQ, ALIVE, FALL, HIDDEN] {
            if player.has_meta(key) {
                player.remove_meta(key);
            }
        }
        if let Some(mut body) =
            object(&player, "body_mesh").and_then(|b| b.try_cast::<Node3D>().ok())
            && saved.len() >= 2
        {
            body.set_transform(saved.at(0).to());
            body.set_visible(
                saved.at(1).booleanize() || (saved.len() < 3 && who::living(&mut player)),
            );
        }
    }
}

fn side() -> Option<Gd<GSSimFcHeld>> {
    global("res://game/fc_player.gd")?
        .get("_held_side")
        .try_to()
        .ok()
}

fn weapon(hash: f64) -> Option<StringName> {
    let table = global("res://game/fc_kill_pov.gd")?;
    let names = table
        .get("_names")
        .try_to::<Gd<GSSimFcWeaponNames>>()
        .ok()?;
    let roles = global("res://game/fc_weapon_roles.gd")?;
    let art = global("AwWeaponArtTable")?;
    let id = names.bind().of(hash, roles, art);
    (!id.is_empty()).then_some(id)
}

fn gun(player: &mut Obj, id: StringName) {
    if PLAYER.own(player) & 1 != 0 {
        player.call("replay_gun", vslice![id]);
    } else if let Some(held) = side() {
        held.bind().replay_gun(player.clone(), id);
    }
}

fn fire(player: &mut Obj, body: Option<&Gd<Node3D>>, row: &AnyArray, shots: Option<Obj>, at: f64) {
    let seq = row.at(7).to::<i64>();
    let seen = player
        .get_meta_ex(SEQ)
        .default(&(-1i64).to_variant())
        .done()
        .to::<i64>();
    if seen == seq {
        return;
    }
    player.set_meta(SEQ, &seq.to_variant());
    if seen < 0 || (seq - seen).rem_euclid(4096) >= 2048 || body.is_none_or(|b| !b.is_visible()) {
        return;
    }
    let Some(mut held) = object(player, "held").and_then(|h| h.try_cast::<Node3D>().ok()) else {
        return;
    };
    let kind = row.at(8).to::<i64>();
    let recoil = global("res://game/fc_player_state.gd")
        .and_then(|p| {
            p.try_cast::<godot::classes::Script>()
                .ok()?
                .get_script_constant_map()
                .get("WATCHED_RECOIL")
        })
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|row| row.get(kind))
        .map_or(Vector2::new(0.6, 0.1), |v| v.to());
    let shot = shots
        .as_ref()
        .filter(|_| at >= 0.0)
        .map_or_else(VarDictionary::new, |shots| {
            let id = player.get("player_id").to::<i64>();
            if !SHOTS.extends(shots) || SHOTS.own(shots) & 1 != 0 {
                return shots.clone().call("take", vslice![id, at]).to();
            }
            shots
                .get("_log")
                .try_to::<Gd<GSSimFcKillcamLog>>()
                .ok()
                .map_or_else(VarDictionary::new, |mut log| log.bind_mut().take(id, at))
        });
    crate::gs_weapon::world_shot::fired(&mut held, recoil, kind, shot.is_empty());
    if !shot.is_empty()
        && let Some(mut shots) = shots
    {
        if !SHOTS.extends(&shots) || SHOTS.own(&shots) & 6 != 0 {
            shots.call("play_shot", vslice![shot, *player, kind]);
        } else {
            GSSimFcKillcamLog::play_shot(shots, shot, player.clone(), kind);
        }
    }
}

fn hide(player: &mut Obj, yard: &Obj, since: i64) {
    let mut hidden = VarArray::new();
    for value in yard.get("_live").to::<AnyArray>().iter_shared() {
        if let Ok(mut old) = value.try_to::<Gd<Node3D>>()
            && old.is_visible()
            && old
                .get_meta_ex("fell_ms")
                .default(&0i64.to_variant())
                .done()
                .to::<i64>()
                >= since
        {
            old.set_visible(false);
            hidden.push(&old.to_variant());
        }
    }
    player.set_meta(HIDDEN, &hidden.to_variant());
}

fn fall(
    player: &mut Obj,
    body: &mut Gd<Node3D>,
    a: &AnyArray,
    b: &AnyArray,
    alpha: f64,
    yard: &Obj,
) {
    let feet = a.at(0).to::<Vector3>().lerp(b.at(0).to(), alpha as f32);
    let yaw = crate::killcam_stage::lerp_angle(
        a.at(1).to::<f64>().to_radians(),
        b.at(1).to::<f64>().to_radians(),
        alpha,
    );
    body.set_global_position(feet);
    body.set_global_basis(Basis::from_axis_angle(Vector3::UP, yaw as f32));
    let visible = body.is_visible();
    body.set_visible(true);
    let death = if player.has_meta("last_death") {
        player.get_meta("last_death")
    } else {
        global("GSPlayerDeath").map_or_else(Variant::nil, |mut class| class.call("new", &[]))
    };
    let made = if let Ok(death) = death.try_to::<Obj>() {
        crate::fc_client::recoil::death::body::fall_body(player, yard.to_variant(), &death, false)
    } else {
        Variant::nil()
    };
    body.set_visible(visible);
    if !made.is_nil() {
        player.set_meta(FALL, &made);
    }
}
