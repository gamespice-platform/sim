//! An award carries the server's final streak, medal list and popup points.
use super::{GSSimFcRecoil, Obj, Stock, name, obj, who};
use crate::any_dict::AnyPush as _;
use crate::fc_announcer::GSSimFcAnnouncer;
use crate::fc_tick::global;
use godot::builtin::AnyArray;
use godot::classes::{Script, Time};
use godot::prelude::*;

static HUD: Stock = Stock::new(
    "fc_hud_base.gd",
    &["note_award", "_build_feedback", "popup"],
);
static VIEW: Stock = Stock::new("fc_presentation_vars_and_frame.gd", &["on_medals"]);
static OWN: Stock = Stock::new("fc_presentation_fields.gd", &["on_own_kill"]);

fn table(path: &'static str, key: &str) -> Option<VarDictionary> {
    global(path)?
        .try_cast::<Script>()
        .ok()?
        .get_script_constant_map()
        .get(key)?
        .try_to()
        .ok()
}

fn as_id(info: &VarDictionary, key: &str) -> i64 {
    info.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or_default()
}

fn medals(info: &VarDictionary) -> AnyArray {
    info.get("medals")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_else(crate::any_dict::no_array)
}

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    fn award(&self, info: VarDictionary, client: Obj) {
        let (Some(mut game), Some(mut hud)) = (obj(&client, "game"), obj(&client, "hud")) else {
            return;
        };
        let me = obj(&client, "player").map_or(0, |p| p.get("player_id").to::<i64>());
        let killer_id = as_id(&info, "killer_id");
        let killer = who::player_of(&mut game, killer_id);
        let victim = who::player_of(&mut game, as_id(&info, "victim_id"));
        let victim_name = name(victim.as_ref(), "?");
        let killer_name = name(killer.as_ref(), "?");
        if !HUD.extends(&hud) || HUD.own(&hud) & 1 != 0 {
            hud.call("note_award", vslice![info, me, victim_name, killer_name]);
        } else {
            Self::note_award(hud, info.clone(), me, victim_name, killer_name);
        }
        if me == 0 || killer_id != me {
            return;
        }
        let Some(mut view) = obj(&client, "presentation") else {
            return;
        };
        let awards = medals(&info);
        let streak = as_id(&info, "streak");
        if !VIEW.extends(&view) || VIEW.own(&view) != 0 {
            view.call("on_medals", vslice![awards]);
        } else {
            Self::medals(view.clone(), awards.clone());
        }
        if !OWN.extends(&view) || OWN.own(&view) != 0 {
            view.call("on_own_kill", vslice![streak, awards]);
        } else {
            Self::own_kill(view, streak, awards);
        }
    }

    #[func]
    fn note_award(
        mut hud: Obj,
        info: VarDictionary,
        me: i64,
        victim_name: GString,
        killer_name: GString,
    ) {
        if hud.get("hit_marker").is_nil() || HUD.own(&hud) & 2 != 0 {
            hud.call("_build_feedback", &[]);
        }
        let killer = as_id(&info, "killer_id");
        let victim = as_id(&info, "victim_id");
        let medals = medals(&info);
        let mut nemeses = hud.get("nemeses").to::<VarDictionary>();
        if killer == me && me != 0 {
            let mut streaks = hud.get("streaks").to::<VarDictionary>();
            let streak = info
                .get("streak")
                .or_else(|| streaks.get(killer))
                .map_or(0, |v| v.to::<i64>());
            streaks.set(killer, streak);
            nemeses.remove(victim);
            let points = info.get("points").map_or(100, |v| v.to::<i64>());
            let text = GString::from(&format!("+{points}"));
            #[cfg(feature = "world_hold")]
            let native = hud
                .clone()
                .try_cast::<crate::hud_widgets::GSSimHudNode>()
                .ok()
                .filter(|_| HUD.own(&hud) & 4 == 0);
            #[cfg(feature = "world_hold")]
            if let Some(node) = native {
                crate::hud_widgets::GSSimHudNode::popup(
                    node,
                    text.clone(),
                    victim_name.clone(),
                    2.6,
                );
            } else {
                hud.call("popup", vslice![text, victim_name, 2.6]);
            }
            #[cfg(not(feature = "world_hold"))]
            hud.call("popup", vslice![text, victim_name, 2.6]);
            let names = table("res://game/fc_awards.gd", "MEDALS").unwrap_or_default();
            if let Some(mut row) = obj(&hud, "medal_row") {
                static ROW: Stock = Stock::new("fc_hud_medal_row.gd", &["add"]);
                let stock = ROW.extends(&row) && ROW.own(&row) == 0;
                for (index, value) in medals.iter_shared().enumerate() {
                    let medal = value.to::<i64>();
                    let label = names.get(medal).map_or_else(
                        || GString::from("?"),
                        |m| m.to::<VarDictionary>().at("name").stringify(),
                    );
                    let delay = index as f64 * 0.14;
                    if stock {
                        Self::add_medal(row.clone(), medal, label, delay);
                    } else {
                        row.call("add", vslice![medal, label, delay]);
                    }
                }
            }
        }
        if victim == me && medals.iter_shared().any(|v| v.to::<i64>() == 10) {
            nemeses.set(killer, true);
            let line = format!("{killer_name} is your NEMESIS");
            let mut text = hud.get("_death_text").stringify().to_string();
            if !text.contains(&line) {
                text.push('\n');
                text.push_str(&line);
                hud.set("_death_text", &GString::from(&text).to_variant());
            }
        }
    }

    #[func]
    fn add_medal(row: Obj, medal: i64, label: GString, delay: f64) {
        let Some(mut looks) = global("res://game/fc_hud_look.gd") else {
            return;
        };
        let look = table("res://game/fc_hud_look.gd", "MEDAL_LOOKS")
            .and_then(|t| t.get(medal))
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .unwrap_or_else(|| varray!["", Color::from_rgb(0.5, 0.5, 0.5)].upcast_any_array());
        let file = look.at(0).stringify();
        let icons = looks.get("_icons").to::<VarDictionary>();
        let icon = icons
            .get(&file)
            .unwrap_or_else(|| looks.call("medal_icon", vslice![file]));
        let mut shown = row.get("shown").to::<AnyArray>();
        shown.push(&vdict!{"medal"=>medal,"label"=>&label,"icon"=>&icon,"colour"=>&look.at(1),"age"=>-delay,"x"=>f64::NAN}.to_variant());
        while shown.len() > 6 {
            shown.remove(0);
        }
    }

    #[func]
    fn medals(view: Obj, medals: AnyArray) {
        let Some(mut announcer) = obj(&view, "announcer") else {
            return;
        };
        let names = table("res://game/fc_awards.gd", "MEDALS").unwrap_or_default();
        let now = Time::singleton().get_ticks_msec() as f64 * 0.001;
        for value in medals.iter_shared() {
            let medal = value.to::<i64>();
            if (0..=4).contains(&medal) {
                continue;
            }
            let Some(entry) = names.get(medal) else {
                continue;
            };
            let sound = entry.to::<VarDictionary>().at("sound").to::<StringName>();
            if let Ok(native) = announcer.clone().try_cast::<GSSimFcAnnouncer>() {
                GSSimFcAnnouncer::request_cue(native, sound, now);
            } else {
                announcer.call("request_cue", vslice![sound, now]);
            }
        }
    }

    #[func]
    fn own_kill(view: Obj, streak: i64, medals: AnyArray) {
        let Some(mut announcer) = obj(&view, "announcer") else {
            return;
        };
        let now = Time::singleton().get_ticks_msec() as f64 * 0.001;
        let has = |id| medals.iter_shared().any(|m| m.to::<i64>() == id);
        if let Ok(native) = announcer.clone().try_cast::<GSSimFcAnnouncer>() {
            GSSimFcAnnouncer::on_own_kill(native, now, streak, has(1), has(0), false);
        } else {
            announcer.call("on_own_kill", vslice![now, streak, has(1), has(0)]);
        }
    }
}
