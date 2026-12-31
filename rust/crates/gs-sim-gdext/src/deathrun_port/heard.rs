//! What one shot sounds like, straight from the signal to the audio desk, and what rattles in a runner's hands as
//! they step.
use super::Obj;
use super::draw::GSSimDeathrunDraw;
use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D, Script};
use godot::prelude::*;
use godot::tools::try_load;
use std::cell::RefCell;
use std::collections::HashMap;

static AUDIO: Stock = Stock::new(
    "dr_audio.gd",
    &["play_at_point", "on_weapon", "weapon_sound"],
);
static PLAYER: Stock = Stock::new("dr_player.gd", &["held_id", "_rig"]);

thread_local! {
    /// Weapon id to (slot, gear class): neither changes in a process.
    static KNOWN: RefCell<HashMap<StringName, (i64, StringName)>> = RefCell::default();
}

/// `ZeeWeaponNet.kind_number`: a kind the pack does not know is a shot.
fn kind_number(outcome: &Obj) -> i64 {
    match outcome.get("kind").stringify().to_string().as_str() {
        "none" => 0,
        "swing" => 2,
        "spawn" => 3,
        "beam" => 4,
        "throw" => 5,
        _ => 1,
    }
}

fn play(audio: &mut Obj, id: &StringName, at: Vector3) {
    #[cfg(feature = "audio")]
    if AUDIO.own(audio) & 1 == 0
        && let Some(manager) = obj(audio, "manager")
        && let Ok(desk) = manager
            .get("play_at_desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        desk.bind().play_at(id, at, 1., 1.);
        return;
    }
    audio.call("play_at_point", vslice![*id, at]);
}

fn weapon(client: &Obj, at: Vector3, kind: i64) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    let own = AUDIO.own(&audio);
    if own & 2 != 0 {
        audio.call("on_weapon", vslice![at, kind]);
        return;
    }
    let id = if own & 4 != 0 {
        audio
            .call("weapon_sound", vslice![kind])
            .try_to_relaxed::<StringName>()
            .unwrap_or_default()
    } else {
        StringName::from(match kind {
            1 => "weapon_shot",
            2 => "weapon_swing",
            3 => "weapon_launch",
            4 => "weapon_beam",
            5 => "weapon_throw",
            _ => "",
        })
    };
    if !id.is_empty() {
        play(&mut audio, &id, at);
    }
}

fn known(player: &mut Obj, id: &StringName) -> (i64, StringName) {
    if let Some(found) = KNOWN.with_borrow(|k| k.get(id).cloned()) {
        return found;
    }
    let slot = player
        .call("weapon_catalogue", &[])
        .try_to::<Obj>()
        .ok()
        .and_then(|mut all| all.call("get_def", vslice![*id]).try_to::<Obj>().ok())
        .map_or(-1, |def| whole(&def, "slot"));
    let gear = try_load::<Script>("res://addons/gs_audio/core/gs_audio_stock.gd")
        .ok()
        .map(|mut stock| stock.call("gear_of_weapon", vslice![*id]).stringify())
        .unwrap_or_default();
    let found = (slot, StringName::from(&gear));
    KNOWN.with_borrow_mut(|k| k.insert(id.clone(), found.clone()));
    found
}

/// The rig this process simulates them with, else the first dealt weapon in the mirrored slot.
fn held(player: &mut Obj) -> StringName {
    if PLAYER.own(player) != 0 {
        return StringName::from(&player.call("held_id", &[]).stringify());
    }
    let rig = obj(player, "weapons").or_else(|| {
        player
            .clone()
            .try_cast::<Node>()
            .ok()?
            .get_node_or_null("Weapons")
            .map(|node| node.upcast())
    });
    if let Some(arsenal) = rig.and_then(|rig| obj(&rig, "arsenal")) {
        return crate::held_slot::current_def(&arsenal)
            .try_to::<Obj>()
            .map(|def| StringName::from(&def.get("id").stringify()))
            .unwrap_or_default();
    }
    let slot = whole(player, "mirror_slot");
    if slot <= 0 || !flag(player, "mirrored") {
        return StringName::default();
    }
    for id in player.get("dealt").to::<AnyArray>().iter_shared() {
        let id = StringName::from(&id.stringify());
        if known(player, &id).0 == slot {
            return id;
        }
    }
    StringName::default()
}

#[godot_api(secondary)]
impl GSSimDeathrunDraw {
    /// The player's own shot, from the drawn rig: a predicted use, heard at the camera the tick it happens.
    #[func]
    fn own_shot(outcome: Obj, client: Obj) {
        if let Some(camera) = obj(&client, "camera").and_then(|c| c.try_cast::<Node3D>().ok()) {
            weapon(&client, camera.get_global_position(), kind_number(&outcome));
        }
    }

    /// Somebody else's shot offline, from the rig in the world.
    #[func]
    fn rig_shot(outcome: Obj, armed: Variant, client: Obj) {
        // They may have left between the shot and the call.
        if let Ok(armed) = armed.try_to::<Gd<Node3D>>() {
            weapon(&client, armed.get_global_position(), kind_number(&outcome));
        }
    }

    /// Somebody else's shot online, from the snapshot. The player's own was heard from their rig, a round trip sooner.
    #[func]
    fn wire_shot(session_id: i64, _times: i64, kind: i64, client: Obj) {
        if session_id == whole(&client, "_watch_id") {
            return;
        }
        let who = obj(&client, "game")
            .map(|game| game.get("players").to::<AnyDictionary>())
            .and_then(|all| all.get(&StringName::from(format!("u{session_id}").as_str())))
            .and_then(|who| who.try_to::<Gd<Node3D>>().ok());
        if let Some(who) = who {
            weapon(&client, who.get_global_position(), kind);
        }
    }

    /// `GSAudioFootsteps.gear_of`: which gear class rattles as this body steps.
    #[func]
    fn gear_of(body: Variant) -> StringName {
        let Some(mut player) = body.try_to::<Obj>().ok().filter(|b| PLAYER.extends(b)) else {
            return StringName::default();
        };
        let id = held(&mut player);
        if id.is_empty() {
            return id;
        }
        known(&mut player, &id).1
    }

    /// `DrModule._keep_the_round_full`: the stand-ins brought to the quota. The caller's own clock runs it.
    #[func]
    fn stand_ins(mut module: Obj) {
        crate::gs_bot::quota::stand_ins(&mut module);
    }
}
