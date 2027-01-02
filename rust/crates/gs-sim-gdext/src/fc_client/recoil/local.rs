//! Local hit, death and wall-movement feedback. Only the local player's health drives the camera and HUD.
use super::GSSimFcRecoil;
use crate::any_dict::AnyPush as _;
use crate::fc_tick::who;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Node, Time};
use godot::prelude::*;

type Obj = Gd<Object>;
static PRESENT: Stock = Stock::new(
    "fc_presentation_vars_and_frame.gd",
    &["on_hurt", "on_died", "on_wall_run", "on_wall_jumped"],
);
static FX: Stock = Stock::new("gs_fx_manager.gd", &["flash", "spawn"]);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    fn wall_run(&self, running: bool, client: Obj) {
        if running && let Some(mut view) = obj(&client, "presentation") {
            if PRESENT.own(&view) & 4 != 0 {
                view.call("on_wall_run", vslice![true]);
            } else {
                Self::wall_sound(view, false);
            }
        }
    }

    #[func]
    fn wall_jump(&self, client: Obj) {
        if let Some(mut view) = obj(&client, "presentation") {
            if PRESENT.own(&view) & 8 != 0 {
                view.call("on_wall_jumped", &[]);
            } else {
                Self::wall_sound(view, true);
            }
        }
    }

    #[func]
    fn view_turned(&self, degrees: f64, mut client: Obj) {
        let angle = num(&client, "_view_turn_left") + degrees;
        client.set("_view_turn_left", &angle.to_variant());
    }

    #[func]
    fn wall_sound(view: Obj, jumped: bool) -> i64 {
        sound(
            &view,
            if jumped { "wall_jump" } else { "wall_run" },
            1.0,
            1.0,
        )
    }

    #[func]
    fn local_damage(&self, damage: Obj, client: Obj) {
        let player = obj(&client, "player");
        let amount = num(&damage, "amount");
        if let Some(player) = &player {
            if let Some(tune) = obj(player, "controller").and_then(|c| obj(&c, "tunables"))
                && let Some(mut aim) = obj(&client, "_aim_break")
            {
                let scale = flinch_scale(&client, player);
                crate::hit_flinch::note_hit(
                    &mut aim,
                    Time::singleton().get_ticks_msec() as f64 * 0.001,
                    &tune,
                    amount,
                    scale,
                );
            }
            direction(&client, player, &damage);
        }
        if let Some(mut view) = obj(&client, "presentation") {
            let lethal = player
                .and_then(|p| obj(&p, "health"))
                .is_some_and(|h| !h.get("alive").booleanize());
            if !PRESENT.extends(&view) || PRESENT.own(&view) & 1 != 0 {
                view.call("on_hurt", vslice![amount, lethal]);
            } else {
                Self::hurt_feedback(view, amount, lethal);
            }
        }
    }

    #[func]
    fn local_death(&self, _damage: Obj, mut client: Obj) {
        if let Some(mut aim) = obj(&client, "_aim_break") {
            crate::hit_flinch::clear(&mut aim);
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        let died = client.get("_died_at_ms").to::<i64>();
        if died == 0 || now - died > 2000 {
            client.set("_died_at_ms", &now.to_variant());
        }
        let (Some(mut view), Some(player)) = (obj(&client, "presentation"), obj(&client, "player"))
        else {
            return;
        };
        if let Some(mut timeline) = crate::fc_tick::global("res://game/fc_load_timeline.gd") {
            timeline.call("first_use", vslice!["death"]);
        }
        let mut where_ = Transform3D::IDENTITY;
        where_.origin = player.get("global_position").to();
        if !PRESENT.extends(&view) || PRESENT.own(&view) & 2 != 0 {
            view.call("on_died", vslice![where_]);
        } else {
            Self::death_feedback(view, where_);
        }
        let pending = client.get("_pending_killview").to::<AnyArray>();
        if let (Some(clip), Some(info)) = (pending.get(0), pending.get(1)) {
            client.set(
                "_pending_killview",
                &crate::any_dict::no_array().to_variant(),
            );
            if let (Ok(clip), Ok(info)) = (clip.try_to(), info.try_to()) {
                self.killview(clip, info, client);
            }
        }
    }

    #[func]
    fn hurt_feedback(view: Obj, amount: f64, lethal: bool) {
        if !lethal {
            let weight = (amount / 40.0).clamp(0.0, 1.0);
            sound(&view, "hurt", 0.5 + weight * 0.5, 1.08 - weight * 0.14);
        }
        if let Some(mut fx) = obj(&view, "fx") {
            if let Some(desk) = desk(&fx, 1) {
                crate::gs_fx::desk::GSSimFxDesk::flash(desk, StringName::from("hurt_flash"));
            } else {
                fx.call("flash", vslice![StringName::from("hurt_flash")]);
            }
            spawn(&mut fx, "hurt_shake", Transform3D::IDENTITY);
        }
    }

    #[func]
    fn death_feedback(view: Obj, mut location: Transform3D) {
        sound(&view, "died", 1.0, 1.0);
        if let Some(mut announcer) = obj(&view, "announcer") {
            if let Ok(native) = announcer
                .clone()
                .try_cast::<crate::fc_announcer::GSSimFcAnnouncer>()
            {
                crate::fc_announcer::GSSimFcAnnouncer::on_own_death(native);
            } else {
                announcer.call("on_own_death", &[]);
            }
        }
        let Some(mut fx) = obj(&view, "fx") else {
            return;
        };
        if obj(&view, "settings").is_none_or(|mut s| {
            s.call("get_bool", vslice![StringName::from("gore"), true])
                .booleanize()
        }) {
            let mut ahead = fx.get("viewer_forward").to::<Vector3>();
            ahead.y = 0.0;
            if ahead.length_squared() > 0.0001 {
                location.origin += ahead.normalized() * 1.5;
            }
            spawn(&mut fx, "death_burst", location);
        }
        spawn(&mut fx, "death_shake", Transform3D::IDENTITY);
    }
}

fn flinch_scale(client: &Obj, player: &Obj) -> f64 {
    let (Some(mut rig), Some(rules)) = (
        obj(player, "weapons"),
        obj(client, "game").and_then(|g| obj(&g, "ads_rules")),
    ) else {
        return 1.0;
    };
    static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["current_def"]);
    let def = if RIG.extends(&rig) && RIG.own(&rig) == 0 {
        let Some(arsenal) = obj(&rig, "arsenal") else {
            return 1.0;
        };
        crate::held_slot::current_def(&arsenal)
    } else {
        rig.call("current_def", &[])
    };
    let Ok(def) = def.try_to::<Obj>() else {
        return 1.0;
    };
    let id = def.get("id").to::<StringName>();
    static ADS: Stock = Stock::new("aw_ads_rules.gd", &["hit_flinch_for"]);
    if !ADS.extends(&rules) || ADS.own(&rules) != 0 {
        return rules.clone().call("hit_flinch_for", vslice![id]).to();
    }
    crate::gs_weapon::view_hooks::GSSimWeaponViewHooks::value_for(
        rules,
        id,
        GString::from("hit_flinch_multiplier"),
    )
    .to()
}

fn direction(client: &Obj, player: &Obj, damage: &Obj) {
    let Some(mut hud) = obj(client, "hud").and_then(|h| obj(&h, "damage_dirs")) else {
        return;
    };
    let attacker = damage.get("attacker").to::<i64>();
    if attacker == player.get("player_id").to::<i64>() {
        return;
    }
    let shooter = obj(client, "game")
        .filter(|_| attacker != 0)
        .and_then(|mut game| who::player_of(&mut game, attacker))
        .filter(|p| p != player);
    let source = if let Some(shooter) = shooter {
        shooter.get("global_position").to::<Vector3>()
    } else {
        let dir = damage.get("direction").to::<Vector3>();
        if dir.length_squared() <= 0.0001 {
            return;
        }
        player.get("global_position").to::<Vector3>() - dir.normalized() * 10.0
    };
    if source == Vector3::INF {
        return;
    }
    static HUD: Stock = Stock::new("fc_hud_damage_dirs.gd", &["note_hit"]);
    if !HUD.extends(&hud) || HUD.own(&hud) != 0 {
        hud.call("note_hit", vslice![source]);
        return;
    }
    let mut hits = hud.get("_hits").to::<AnyArray>();
    for value in hits.iter_shared() {
        let mut hit = value.to::<VarDictionary>();
        if hit.at("source").to::<Vector3>().distance_to(source) < 1.0 {
            hit.set("age", 0.0);
            hit.set("source", source);
            return;
        }
    }
    hits.push(&vdict! {"source"=>source,"age"=>0.0}.to_variant());
    if let Ok(mut node) = hud.try_cast::<Node>() {
        node.set_process(true);
    }
}

pub(super) fn sound(view: &Obj, name: &str, volume: f64, pitch: f64) -> i64 {
    let Some(mut audio) = obj(view, "audio") else {
        return 0;
    };
    let id = StringName::from(name);
    #[cfg(feature = "audio")]
    {
        static AUDIO: Stock = Stock::new("gs_audio_manager.gd", &["play", "_start"]);
        if AUDIO.extends(&audio)
            && AUDIO.own(&audio) == 0
            && let Ok(desk) = audio
                .get("desk")
                .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
        {
            return desk.bind().start(id, Vector3::ZERO, false, volume, pitch);
        }
    }
    audio.call("play", vslice![id, volume, pitch]).to()
}

fn desk(fx: &Obj, hook: u32) -> Option<Gd<crate::gs_fx::desk::GSSimFxDesk>> {
    if !FX.extends(fx) || FX.own(fx) & hook != 0 {
        return None;
    }
    fx.get("_desk").try_to().ok()
}

pub(super) fn spawn(fx: &mut Obj, name: &str, at: Transform3D) {
    let id = StringName::from(name);
    if let Some(desk) = desk(fx, 2) {
        crate::gs_fx::desk::GSSimFxDesk::spawn(desk, id, at, 1.0);
    } else {
        fx.call("spawn", vslice![id, at]);
    }
}
