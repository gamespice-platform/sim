//! A kill clip can arrive before its victim's death snapshot. Wait for the body watch and cancel stale timers.
use super::GSSimFcRecoil;
use crate::fc_tick::{path, who};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Input, Node, Time};
use godot::prelude::*;

type Obj = Gd<Object>;

fn blocked(client: &Obj) -> bool {
    let Some(mut cam) = obj(client, "killcam") else {
        return false;
    };
    static CAM: Stock = Stock::new("gs_killcam_host.gd", &["is_playing"]);
    let playing = if !CAM.extends(&cam) || CAM.own(&cam) != 0 {
        cam.call("is_playing", &[]).booleanize()
    } else {
        obj(&cam, "killcam").is_some_and(|k| k.get("state").to::<i64>() != 0)
    };
    if playing {
        return true;
    }
    let Some(mut game) = obj(client, "game") else {
        return false;
    };
    if !obj(&game, "match_node").is_some_and(|m| m.get("state").to::<i64>() == 5) {
        return false;
    }
    static GAME: Stock = Stock::new("fc_game_combat.gd", &["rule"]);
    let seconds = if !GAME.extends(&game) || GAME.own(&game) != 0 {
        game.call("rule", vslice!["killcam"]).to::<f64>()
    } else {
        game.get("movement_rules")
            .to::<VarDictionary>()
            .get("killcam")
            .map_or(7.0, |v| crate::game_frame::float(&v))
    };
    seconds > 0.0
}

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    pub(crate) fn killview(&self, clip: VarDictionary, info: VarDictionary, mut client: Obj) {
        if obj(&client, "killview").is_none() || blocked(&client) {
            return;
        }
        let player = obj(&client, "player");
        if player.as_ref().is_some_and(|p| who::living(&mut p.clone())) {
            client.set("_pending_killview", &varray![&clip, &info].to_variant());
            return;
        }
        client.set("_pending_killview", &VarArray::new().to_variant());
        let turn = client.get("_killview_turn").to::<i64>() + 1;
        client.set("_killview_turn", &turn.to_variant());
        let died = client.get("_died_at_ms").to::<i64>();
        if client.get("_respawn_asked_ms").to::<i64>() == died {
            #[cfg(feature = "remote_render")]
            crate::fc_client::client_loop::input::ask_respawn(&mut client);
            #[cfg(not(feature = "remote_render"))]
            client.call("_ask_respawn", &[]);
        }
        let delay = obj(&client, "FcSpectate").map_or(0.0, |s| num(&s, "killview_delay"));
        let left = if died == 0 {
            0.0
        } else {
            delay - (Time::singleton().get_ticks_msec() as i64 - died) as f64 / 1000.0
        };
        if left > 0.0
            && let Ok(node) = client.clone().try_cast::<Node>()
            && node.is_inside_tree()
            && let Some(mut timer) = node
                .get_tree_or_null()
                .map(|mut tree| tree.create_timer(left))
        {
            let id = player.map_or(0, |p| p.get("player_id").to::<i64>());
            let callback = self
                .to_gd()
                .callable("resume_killview")
                .bindv(&varray![&client, turn, id, &clip, &info]);
            timer.connect("timeout", &callback);
            return;
        }
        play(&mut client, clip, info);
    }

    #[func]
    fn resume_killview(
        &self,
        client: Option<Obj>,
        turn: i64,
        id: i64,
        clip: VarDictionary,
        info: VarDictionary,
    ) {
        let Some(mut client) = client.filter(|c| c.is_instance_valid()) else {
            return;
        };
        if client.get("_killview_turn").to::<i64>() != turn || blocked(&client) {
            return;
        }
        let Some(mut player) = obj(&client, "player") else {
            return;
        };
        if player.get("player_id").to::<i64>() != id || who::living(&mut player) {
            return;
        }
        play(&mut client, clip, info);
    }

    #[func]
    fn hide_killer(mut client: Obj, id: i64) {
        client.set("_killview_eye_killer", &Variant::nil());
        if id == 0
            || !path(&client, &["killview", "kv", "rules"])
                .is_some_and(|r| r.get("camera").to::<i64>() == 0)
        {
            return;
        }
        let Some(mut game) = obj(&client, "game") else {
            return;
        };
        let Some(killer) = who::player_of(&mut game, id) else {
            return;
        };
        if obj(&client, "player").as_ref() == Some(&killer) {
            return;
        }
        client.set("_killview_eye_killer", &killer.to_variant());
        Self::keep_killer(client);
    }

    #[func]
    pub(crate) fn keep_killer(client: Obj) {
        if client.get("_killview_eye_killer").is_nil() {
            return;
        }
        let active = path(&client, &["killview", "kv", "killcam"])
            .is_some_and(|cam| cam.get("state").to::<i64>() != 0);
        if !active {
            Self::show_killer(client);
            return;
        }
        if let Some(mut mesh) = path(&client, &["_killview_eye_killer", "body_mesh"]) {
            mesh.set("visible", &false.to_variant());
        }
    }

    #[func]
    fn show_killer(mut client: Obj) {
        let killer = obj(&client, "_killview_eye_killer");
        client.set("_killview_eye_killer", &Variant::nil());
        if let Some(mut killer) = killer
            && who::living(&mut killer)
            && let Some(mut mesh) = obj(&killer, "body_mesh")
        {
            mesh.set("visible", &true.to_variant());
        }
        if let Some(mut spectator) = obj(&client, "_spectator") {
            #[cfg(feature = "remote_render")]
            if let Ok(native) = spectator
                .clone()
                .try_cast::<crate::fc_client::spectator::GSSimFcSpectator>()
            {
                native.bind().eye_body(client, true);
                return;
            }
            spectator.call("eye_body", vslice![client, true]);
        }
    }
}

fn play(client: &mut Obj, clip: VarDictionary, info: VarDictionary) {
    let Some(mut view) = obj(client, "killview") else {
        return;
    };
    let player = obj(client, "player");
    let mut shown = info.duplicate_shallow();
    shown.set(
        "killer",
        &info
            .get("killer")
            .map_or_else(GString::new, |v| v.stringify()),
    );
    shown.set(
        "victim_id",
        player
            .as_ref()
            .map_or(0, |p| p.get("player_id").to::<i64>()),
    );
    let weapon = info
        .get("weapon")
        .map_or_else(GString::new, |v| v.stringify());
    let id = StringName::from(&weapon);
    let label = crate::fc_tick::weapon_def(&id.to_variant())
        .map(|d| d.get("display_name").stringify())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| weapon.capitalize());
    shown.set("weapon", &label);
    if let Some(mut arms) = obj(client, "_killer_arms_pov") {
        arms.set("kill_weapon", &id.to_variant());
    }
    if let Some(mut timeline) = crate::fc_tick::global("res://game/fc_load_timeline.gd") {
        timeline.call("first_use", vslice!["killview"]);
    }
    if let Some(mut board) = path(client, &["game_menu", "scoreboard"])
        && board.get("visible").booleanize()
        && !Input::singleton().is_action_pressed("arena_scoreboard")
    {
        board.call("close", &[]);
        client.set("_summary_board_open", &false.to_variant());
    }
    let killer = clip.get("killer").map_or(0, |v| v.to::<i64>());
    #[cfg(feature = "killview")]
    let started = crate::killcam_clock::client::play(&mut view, clip, shown);
    #[cfg(not(feature = "killview"))]
    let started = view.call("play", vslice![clip, shown]).booleanize();
    if started {
        GSSimFcRecoil::hide_killer(client.clone(), killer);
    }
}
