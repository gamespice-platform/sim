//! Client notices shared by the authoritative local world and the network bridge.
use super::{GSSimZzFrame, Obj, obj, pins};
use crate::{zz_asks::dict, zz_own::says_again, zz_tick::int};
use godot::prelude::*;

pub(crate) fn play(client: &Obj, id: &str) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    let id = StringName::from(id);
    if crate::zz_own::says_again(&audio, &["play"]) {
        audio.call("play", vslice![id]);
    } else if let Some(mut manager) = obj(&audio, "manager") {
        crate::audio_nodes::play(&mut manager, id, 1.);
    }
}

fn say(client: &Obj, text: &str, colour: Color) {
    if let Some(mut chat) = obj(client, "chat") {
        chat.call("say_locally", vslice![text, colour]);
    }
}

fn name(client: &Obj, id: i64) -> String {
    pins::player(client, id).map_or_else(
        || "somebody".to_owned(),
        |p| p.get("display_name").stringify().to_string(),
    )
}

fn feed(client: &Obj, id: i64, by: i64, verb: &str, why: &StringName, kind: &StringName) -> String {
    let own = id == int(client, "_watch_id");
    let who = if own {
        String::new()
    } else {
        name(client, id)
    };
    let by = if by != 0 && kind.is_empty() {
        name(client, by)
    } else {
        String::new()
    };
    feed_text(&who, verb, &by, why, kind, own)
}

/// One feed line. `own`: it is about the person reading it, so "You" and a verb that agrees with it.
fn feed_text(
    who: &str,
    verb: &str,
    by: &str,
    why: &StringName,
    kind: &StringName,
    own: bool,
) -> String {
    let who = if own { "You" } else { who };
    let verb = if own {
        match verb {
            "is down" => "are down",
            "is back" => "are back",
            "was picked up" => "were picked up",
            _ => verb,
        }
    } else {
        verb
    };
    if !kind.is_empty() {
        return format!("{who} {verb} ({})", kind.to_string().replace('_', " "));
    }
    if !by.is_empty() {
        return format!("{who} {verb} ({by})");
    }
    if *why == "fell" {
        return format!("{who} fell");
    }
    if *why == "bled" {
        return format!("{who} bled out");
    }
    format!("{who} {verb}")
}

fn moment(
    client: &Obj,
    who: &godot::classes::Node3D,
    kind: &StringName,
    weapon: &StringName,
    dead: bool,
) {
    let Some(mut cam) = obj(client, "killcam") else {
        return;
    };
    let subject = who.get("player_id").to::<StringName>();
    let by = if kind.is_empty() {
        "the horde".to_owned()
    } else {
        format!("a {kind}")
    };
    let what = format!("{} to {by}", if dead { "fell" } else { "went down" });
    if crate::zz_own::says_again(&cam, &["note_moment"]) {
        cam.call(
            "note_moment",
            vslice![subject, what, "THE LAST STAND", *weapon],
        );
        return;
    }
    let Some(mut buffer) = obj(&cam, "buffer") else {
        return;
    };
    let time = cam.get("now_fn").to::<Callable>();
    let value = if time.method_name().is_some_and(|v| v == "killcam_time") {
        crate::zz_tick::usec() as f64 / 1_000_000.
    } else {
        time.call(&[]).to::<f64>()
    };
    let event = vdict! {"subject"=>&GString::from(&subject),"what"=>what,"title"=>"THE LAST STAND","weapon_id"=>&GString::from(weapon)};
    let key = StringName::from("moment");
    if !crate::zz_own::says_again(&buffer, &["note_event"])
        && let Ok(mut ring) = buffer
            .get("_ring")
            .try_to::<Gd<crate::killcam_stage::GSSimKillcamRing>>()
    {
        ring.bind_mut().note(value, key, event);
    } else {
        buffer.call("note_event", vslice![value, key, event]);
    }
}

fn killer(client: &Obj, by: &StringName) -> (i64, StringName) {
    if *by == "local" {
        return (int(client, "_watch_id"), StringName::default());
    }
    if by.to_string().starts_with('u') {
        return (pins::session(client, by), StringName::default());
    }
    (0, by.clone())
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn notice_death(
        id: i64,
        by: i64,
        why: StringName,
        kind: StringName,
        weapon: StringName,
        client: Obj,
    ) {
        let who = pins::player(&client, id);
        if let Some(who) = &who {
            moment(&client, who, &kind, &weapon, true);
        }
        if id == int(&client, "_watch_id") {
            play(&client, "you_are_dead");
        }
        say(
            &client,
            &feed(&client, id, by, "died", &why, &kind),
            Color::from_rgb(0.95, 0.5, 0.45),
        );
        let (Some(who), Some(mut view)) = (who, obj(&client, "world_view")) else {
            return;
        };
        pins::unpin(&mut view, &who);
        if let Some(figure) = obj(&who.clone().upcast(), "figure")
            && figure.get("visible").booleanize()
        {
            let velocity = obj(&who.clone().upcast(), "controller")
                .and_then(|ctrl| obj(&ctrl, "state"))
                .map_or(Vector3::ZERO, |s| s.get("velocity").to());
            view.call("drop_survivor", vslice![figure, who.get("death"), velocity]);
        }
    }
    #[func]
    fn notice_down(id: i64, by: i64, why: StringName, kind: StringName, client: Obj) {
        let who = pins::player(&client, id);
        if let Some(who) = &who {
            moment(&client, who, &kind, &StringName::default(), false);
        }
        if id == int(&client, "_watch_id") {
            play(&client, "you_are_down");
            pins::shout(&client, "YOU ARE DOWN", 2.);
        } else {
            if let (Some(who), Some(mut audio)) = (who, obj(&client, "audio")) {
                crate::zz_client_fx::hands_watch::at(
                    &mut audio,
                    &StringName::from("call_medic"),
                    who.get_global_position(),
                );
            }
            say(
                &client,
                &feed(&client, id, by, "is down", &why, &kind),
                Color::from_rgb(0.98, 0.7, 0.4),
            );
        }
    }
    #[func]
    fn notice_revive(id: i64, by: i64, client: Obj) {
        if id == int(&client, "_watch_id") {
            play(&client, "you_are_up");
        }
        let mut text = feed(
            &client,
            id,
            0,
            "was picked up",
            &StringName::default(),
            &StringName::default(),
        );
        if by != 0 {
            text.push_str(&format!(" by {}", name(&client, by)));
        }
        say(&client, &text, Color::from_rgb(0.6, 0.95, 0.6));
    }
    #[func]
    fn notice_rescue(id: i64, client: Obj) {
        say(
            &client,
            &feed(
                &client,
                id,
                0,
                "is back",
                &StringName::default(),
                &StringName::default(),
            ),
            Color::from_rgb(0.6, 0.95, 0.6),
        );
    }
    #[func]
    fn notice_defib(id: i64, by: i64, client: Obj) {
        if let Some(body) = pins::player(&client, id)
            && let Some(mut audio) = obj(&client, "audio")
        {
            let point = crate::zz_survivor::feet(&body.clone().upcast()) + Vector3::UP * 0.3;
            crate::zz_music::defib(&mut audio, &StringName::from("defib_zap"), point);
        }
        if id == int(&client, "_watch_id") {
            play(&client, "you_are_up");
        }
        say(
            &client,
            &format!(
                "{} was shocked back by {}",
                name(&client, id),
                name(&client, by)
            ),
            Color::from_rgb(0.6, 0.95, 0.6),
        );
    }
    #[func]
    fn notice_bile(id: i64, _seconds: f64, client: Obj) {
        if id != int(&client, "_watch_id") {
            return;
        }
        let Some(mut effects) = obj(&client, "game").and_then(|game| obj(&game, "effects")) else {
            return;
        };
        let key = StringName::from("bile");
        if !crate::zz_own::says_again(&effects, &["flash"])
            && let Ok(desk) = effects
                .get("_desk")
                .try_to::<Gd<crate::gs_fx::desk::GSSimFxDesk>>()
        {
            crate::gs_fx::desk::GSSimFxDesk::flash(desk, key);
        } else {
            effects.call("flash", vslice![key]);
        }
    }
    #[func]
    fn notice_box(id: i64, kind: StringName, _title: GString, message: GString, client: Obj) {
        let who = pins::player(&client, id);
        let point = who
            .as_ref()
            .map_or(Vector3::ZERO, |p| p.get_global_position());
        if id == int(&client, "_watch_id") {
            play(&client, "box_open");
        } else if who.is_some()
            && let Some(mut audio) = obj(&client, "audio")
        {
            crate::zz_client_fx::hands_watch::at(&mut audio, &StringName::from("box_open"), point);
        }
        let boxes = obj(&client, "game").and_then(|game| obj(&game, "boxes"));
        if obj(&client, "link").is_some()
            && let Some(mut sounds) = boxes.as_ref().and_then(|b| obj(b, "sounds"))
        {
            #[cfg(feature = "volumes")]
            crate::zz::loot::opening::sound(&mut sounds, &kind, "reward", point);
            #[cfg(not(feature = "volumes"))]
            sounds.call("fire", vslice![kind, StringName::from("reward"), point]);
        }
        let colour = dict(&client, "_box_colours")
            .get(&kind)
            .map_or(Color::from_rgb(0.8, 0.6, 0.25), |v| v.to());
        if let Some(mut hud) = obj(&client, "hud") {
            let title = boxes.as_ref().map_or_else(
                || GString::from("Box"),
                |b| {
                    dict(b, "types")
                        .get(&kind)
                        .and_then(|v| v.to::<VarDictionary>().get("title"))
                        .map_or_else(|| GString::from(&kind), |v| v.stringify())
                },
            );
            let opener = GString::from(&name(&client, id));
            if says_again(&hud, &["box_banner"]) {
                hud.call("box_banner", vslice![message, GString::new(), colour]);
            } else {
                Self::box_banner(hud.clone(), message.clone(), GString::new(), colour);
            }
            if says_again(&hud, &["box_notice"]) {
                hud.call("box_notice", vslice![title, opener, colour]);
            } else {
                Self::box_notice(hud, title, opener, colour);
            }
        }
        if let (Some(view), Some(who)) = (
            obj(&client, "world_view").and_then(|v| v.try_cast::<godot::classes::Node3D>().ok()),
            who,
        ) {
            Self::open_chest(Some(view), Some(who), colour);
        }
        if obj(&client, "link").is_none() {
            say(&client, &message.to_string(), colour);
        }
    }
    /// The feed's wording alone, for a suite.
    #[func]
    fn feed_line(
        who: GString,
        verb: GString,
        by: GString,
        why: StringName,
        kind: StringName,
        own: bool,
    ) -> GString {
        GString::from(
            feed_text(
                &who.to_string(),
                &verb.to_string(),
                &by.to_string(),
                &why,
                &kind,
                own,
            )
            .as_str(),
        )
    }
    #[func]
    fn local_death(id: StringName, by: StringName, why: StringName, client: Obj) {
        let who = pins::session(&client, &id);
        let (by, kind) = killer(&client, &by);
        let weapon = obj(&client, "game")
            .and_then(|game| crate::zz_asks::player(&game, &id.to_variant()))
            .map_or_else(StringName::default, |p| p.get("death_weapon").to());
        Self::notice_death(who, by, why, kind, weapon, client);
    }
    #[func]
    fn local_down(id: StringName, by: StringName, why: StringName, client: Obj) {
        let who = pins::session(&client, &id);
        let (by, kind) = killer(&client, &by);
        Self::notice_down(who, by, why, kind, client);
    }
    #[func]
    fn local_revive(id: StringName, by: StringName, client: Obj) {
        Self::notice_revive(pins::session(&client, &id), killer(&client, &by).0, client);
    }
    #[func]
    fn local_rescue(id: StringName, client: Obj) {
        Self::notice_rescue(pins::session(&client, &id), client);
    }
    #[func]
    fn local_healed(id: StringName, _by: StringName, _amount: f64, client: Obj) {
        if id == "local" {
            play(&client, "healed");
        }
    }
    #[func]
    fn local_bile(id: StringName, seconds: f64, client: Obj) {
        Self::notice_bile(pins::session(&client, &id), seconds, client);
    }
    #[func]
    fn local_box(id: StringName, kind: StringName, title: GString, message: GString, client: Obj) {
        Self::notice_box(pins::session(&client, &id), kind, title, message, client);
    }
}
