//! A confirmed hit from the network or the local authority.
use super::GSSimFcRecoil;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::Control;
use godot::prelude::*;

type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "fc_client_hud_and_camera.gd",
    &["_on_hit", "_draw_body_hit", "camera_position"],
);
static GAME: Stock = Stock::new("fc_game_unlag.gd", &["player_for"]);
static HUD: Stock = Stock::new("fc_hud_base.gd", &["note_hit"]);
static PRESENT: Stock = Stock::new("fc_presentation_fields.gd", &["on_hit_confirmed"]);
static BODY: Stock = Stock::new("fc_presentation_vars_and_frame.gd", &["on_body_hit"]);
static BLOOD: Stock = Stock::new("fc_blood.gd", &["on_body_hit", "splat_behind", "splat_ray"]);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["shot_fx"]);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn offline_confirmed(
        &self,
        attacker: i64,
        victim: i64,
        amount: f64,
        point: Vector3,
        headshot: bool,
        lethal: bool,
        client: Obj,
    ) {
        if obj(&client, "player")
            .is_none_or(|player| player.get("player_id").to::<i64>() != attacker)
        {
            return;
        }
        self.confirmed(
            vdict! {
                "victim_id" => victim, "amount" => amount, "point" => point,
                "headshot" => headshot, "lethal" => lethal,
            },
            client,
        );
    }

    #[func]
    fn confirmed(&self, info: VarDictionary, mut client: Obj) {
        if CLIENT.own(&client) & 1 != 0 {
            client.call("_on_hit", vslice![info]);
        } else {
            Self::hit_stock(client, info);
        }
    }

    #[func]
    fn hit_stock(mut client: Obj, info: VarDictionary) {
        let Some(mut hud) = obj(&client, "hud") else {
            return;
        };
        let victim = info
            .get("victim_id")
            .and_then(|value| value.try_to_relaxed::<i64>().ok())
            .unwrap_or_default();
        let mut point = info
            .get("point")
            .and_then(|value| value.try_to::<Vector3>().ok())
            .unwrap_or_default();
        if point.length() < 0.05
            && let Some(mut game) = obj(&client, "game")
        {
            let body = if !GAME.extends(&game) || GAME.own(&game) != 0 {
                game.call("player_for", vslice![victim])
                    .try_to::<Obj>()
                    .ok()
            } else {
                game.get("_players")
                    .to::<VarDictionary>()
                    .get(victim)
                    .and_then(|v| v.try_to::<Obj>().ok())
            };
            if let Some(body) = body {
                point = body.get("global_position").to::<Vector3>() + Vector3::UP * 1.3;
            }
        }
        let amount = info
            .get("amount")
            .map_or(0.0, |value| crate::game_frame::float(&value));
        let lethal = info.get("lethal").is_some_and(|v| v.booleanize());
        let head = info.get("headshot").is_some_and(|v| v.booleanize());
        let armored = info.get("armored").is_some_and(|v| v.booleanize());
        let view = obj(&client, "presentation");
        if let Some(settings) = view.as_ref().and_then(|view| obj(view, "settings")) {
            let values = settings.get("_values").to::<AnyDictionary>();
            let marker = values
                .get(&StringName::from("hitmarker"))
                .is_none_or(|v| v.booleanize());
            let numbers = values
                .get(&StringName::from("hitmarker_hp"))
                .is_some_and(|v| v.booleanize());
            hud.set("hitmarker_enabled", &marker.to_variant());
            hud.set("hit_numbers_enabled", &numbers.to_variant());
        }
        if !HUD.extends(&hud) || HUD.own(&hud) != 0 {
            hud.call("note_hit", vslice![victim, amount, point, head, lethal]);
        } else {
            Self::note_hit(hud, victim, amount, point, head, lethal);
        }
        if let Some(mut view) = view {
            if !PRESENT.extends(&view) || PRESENT.own(&view) != 0 {
                view.call("on_hit_confirmed", vslice![lethal, head, armored]);
            } else {
                Self::confirm_sound(view.clone(), lethal, head, armored);
            }
            let eye = if CLIENT.own(&client) & 4 != 0 {
                client.call("camera_position", &[]).to()
            } else {
                obj(&client, "player")
                    .and_then(|player| obj(&player, "camera"))
                    .map_or(Vector3::ZERO, |camera| camera.get("global_position").to())
            };
            if !BODY.extends(&view) || BODY.own(&view) != 0 {
                view.call("on_body_hit", vslice![victim, point, eye]);
            } else {
                Self::body_hit(view, victim, point, eye);
            }
        }
        if CLIENT.own(&client) & 2 != 0 {
            client.call("_draw_body_hit", vslice![point]);
        } else {
            Self::draw_body_hit(client, point);
        }
    }

    #[func]
    fn note_hit(mut hud: Obj, victim: i64, amount: f64, point: Vector3, head: bool, lethal: bool) {
        if obj(&hud, "hit_marker").is_none() {
            hud.call("_build_feedback", &[]);
        }
        if hud.get("hitmarker_enabled").booleanize()
            && let Some(mut marker) =
                obj(&hud, "hit_marker").and_then(|marker| marker.try_cast::<Control>().ok())
        {
            crate::hud_piece::marker::flash(&mut marker, lethal, head);
        }
        if amount > 0.0
            && hud.get("hit_numbers_enabled").booleanize()
            && let Some(mut numbers) =
                obj(&hud, "damage_numbers").and_then(|numbers| numbers.try_cast::<Control>().ok())
        {
            crate::hud_piece::marker::add(
                &mut numbers,
                victim,
                amount,
                point,
                Vector2::new(f32::NAN, f32::NAN),
                head,
            );
        }
    }

    #[func]
    fn confirm_sound(view: Obj, lethal: bool, head: bool, armored: bool) {
        let Some(mut audio) = obj(&view, "audio") else {
            return;
        };
        let id = StringName::from(if lethal {
            "kill_confirmed"
        } else if head {
            "hit_head"
        } else if armored {
            "hit_armor"
        } else {
            "hit_marker"
        });
        #[cfg(feature = "audio")]
        {
            static AUDIO: Stock = Stock::new("gs_audio_manager.gd", &["play", "_start"]);
            if AUDIO.extends(&audio)
                && AUDIO.own(&audio) == 0
                && let Ok(desk) = audio
                    .get("desk")
                    .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
            {
                desk.bind().start(id, Vector3::ZERO, false, 1.0, 1.0);
                return;
            }
        }
        audio.call("play", vslice![id]);
    }

    #[func]
    fn body_hit(view: Obj, victim: i64, point: Vector3, eye: Vector3) {
        let Some(mut blood) = obj(&view, "blood") else {
            return;
        };
        if !BLOOD.extends(&blood) || BLOOD.own(&blood) != 0 {
            blood.call("on_body_hit", vslice![victim, point, eye]);
        } else {
            crate::gs_fx::blood::body(&blood, victim, point, eye, 4.0, 0.8);
        }
    }

    #[func]
    fn draw_body_hit(client: Obj, point: Vector3) {
        if !Self::draws_shots(client.clone()) {
            return;
        }
        let Some(player) = obj(&client, "player") else {
            return;
        };
        let Some(mut rig) = obj(&player, "weapons") else {
            return;
        };
        let fx = if RIG.extends(&rig) && RIG.own(&rig) == 0 {
            obj(&rig, "_fx")
        } else {
            rig.call("shot_fx", &[]).try_to::<Obj>().ok()
        };
        let Some(mut fx) = fx else { return };
        let from = player.get("global_position").to::<Vector3>()
            + Vector3::UP * crate::fc_tick::who::eye_height() as f32;
        if let Ok(mut node) = fx.clone().try_cast::<Node3D>() {
            crate::gs_weapon::aw_effects::confirmed::body(&mut node, point, point - from);
        } else if fx.has_method("play_body_hit") {
            fx.call("play_body_hit", vslice![point, point - from]);
        }
    }
}
