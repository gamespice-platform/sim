//! Stage changes are synchronous with the director's clock. A new wave
//! sets its budget and scales before another release can be taken.
use super::{GSSimZzWaves, Obj, num, obj, whole, zz_asks};
use crate::{
    stock::Stock,
    zz::{life, map_events},
    zz_horde_tick::waves,
    zz_tick::{as_obj, flag},
};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

mod caches;
static SURVIVAL: Stock = Stock::new(
    "zz_survival.gd",
    &[
        "_on_stage",
        "_begin_wave",
        "_set_twist",
        "_draw_twist",
        "_team",
        "_breather",
        "restock",
        "_opening_line",
        "_cleared_line",
        "_won_line",
    ],
);
static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "map_wave_changed",
        "map_announcer_off",
        "survival_finished",
        "stand_up",
        "survivors",
    ],
);
static HORDE: Stock = Stock::new("zz_horde.gd", &["populate_map"]);
static BOXES: Stock = Stock::new("zz_boxes.gd", &["end_round"]);

fn mechanics(game: &Obj) -> Option<Obj> {
    obj(game, "map").and_then(|map| obj(&map, "mechanics"))
}

fn wave_event(game: &mut Obj, index: i64, ended: bool) {
    if GAME.own(game) & 1 != 0 {
        game.call("map_wave_changed", vslice![index, ended]);
        return;
    }
    if let Some(mut owner) = mechanics(game) {
        #[cfg(feature = "movers")]
        crate::zz::mechanics::events::rounds::wave(&mut owner, index, ended);
        #[cfg(not(feature = "movers"))]
        owner.call("wave_changed", vslice![index, ended]);
    }
}

fn silent(game: &mut Obj) -> bool {
    if GAME.own(game) & 2 != 0 {
        return game.call("map_announcer_off", &[]).booleanize();
    }
    let Some(mut owner) = mechanics(game) else {
        return false;
    };
    #[cfg(feature = "movers")]
    return crate::zz::mechanics::events::rounds::silent(&mut owner);
    #[cfg(not(feature = "movers"))]
    owner.call("announcer_off", &[]).booleanize()
}

fn constants(survival: &Obj) -> VarDictionary {
    survival
        .get_script()
        .map(|s| s.get_script_constant_map())
        .unwrap_or_default()
}

fn twists(survival: &Obj) -> VarDictionary {
    constants(survival)
        .get("TWISTS")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn draw(survival: &mut Obj, index: i64) -> StringName {
    if SURVIVAL.own(survival) & 8 != 0 {
        return survival.call("_draw_twist", vslice![index]).to();
    }
    if index % 3 == 1 {
        return StringName::default();
    }
    let last = survival.get("_last_twist");
    let names = twists(survival)
        .keys_array()
        .iter_shared()
        .filter(|name| name != &last)
        .collect::<Vec<_>>();
    let Ok(mut rng) = survival.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return StringName::default();
    };
    if names.is_empty() {
        return StringName::default();
    }
    let chosen = &names[rng.randi_range(0, names.len() as i32 - 1) as usize];
    survival.set("_last_twist", chosen);
    chosen.to()
}

fn set_twist(survival: &mut Obj, horde: &mut Obj, twist: StringName) {
    if SURVIVAL.own(survival) & 4 != 0 {
        survival.call("_set_twist", vslice![twist]);
        return;
    }
    survival.set("twist", &twist.to_variant());
    let spec = twists(survival)
        .get(&twist)
        .and_then(|row| row.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    for (field, key) in [
        ("wave_speed_scale", "speed"),
        ("wave_health_scale", "health"),
    ] {
        horde.set(field, &spec.get(key).unwrap_or_else(|| 1.0f64.to_variant()));
    }
}

fn begin(survival: &mut Obj, game: &mut Obj, horde: &mut Obj, clock: &mut Obj, index: i64) {
    if SURVIVAL.own(survival) & 2 != 0 {
        survival.call("_begin_wave", vslice![index]);
        return;
    }
    if let Some(mut weapons) = constants(survival)
        .get("ZzWeapons")
        .and_then(|v| as_obj(&v))
    {
        weapons.set("wave", &index.to_variant());
    }
    let Some(cfg) = obj(game, "config") else {
        return;
    };
    let count = whole(clock, "count");
    let last = index >= count;
    let every = whole(&cfg, "brute_every_waves");
    let brute = every > 0 && (index % every == 0 || last);
    let twist = if flag(&cfg, "wave_twists") && index >= 3 && !brute {
        draw(survival, index)
    } else {
        StringName::default()
    };
    set_twist(survival, horde, twist.clone());
    let spec = twists(survival)
        .get(&twist)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let scale = |key: &str| spec.get(key).map_or(1., |v| crate::game_frame::float(&v));
    let budget = (num(clock, "budget") * scale("size")).round().max(1.) as i64;
    clock.set("budget", &budget.to_variant());
    let team = if SURVIVAL.own(survival) & 16 != 0 {
        survival.call("_team", &[]).to::<i64>()
    } else {
        zz_asks::team(game)
    };
    let specials = ((index - 1) as f64 * num(&cfg, "wave_specials_growth")
        + if index >= 2 { 1. } else { 0. })
        * (team as f64 / num(&cfg, "survivors_per_wave_special")).max(1.)
        * scale("specials");
    let brutes = if every <= 0 {
        0i64
    } else if last {
        2
    } else {
        i64::from(brute)
    };
    survival.set("_specials_owed", &(specials.round() as i64).to_variant());
    let next_special = (num(survival, "_time") + 6.).to_variant();
    survival.set("_next_special", &next_special);
    survival.set("_brutes_this_wave", &brutes.to_variant());
    survival.set("_brutes_owed", &brutes.to_variant());
    waves::pace(horde, true, true, true);
    waves::send(horde);
    wave_event(game, index, false);
    if !silent(game) {
        let mut line = if last {
            "The last wave".to_owned()
        } else {
            format!("Wave {index} of {count}")
        };
        if let Some(title) = spec.get("title") {
            line.push_str(&format!(" — {}", title));
        }
        game.emit_signal("notice", vslice![line]);
    }
}

fn breather(survival: &mut Obj, game: &mut Obj) {
    if SURVIVAL.own(survival) & 32 != 0 {
        survival.call("_breather", &[]);
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let players = if GAME.own(game) & 16 != 0 {
        crate::zz_tick::rows(&game.call("survivors", &[]))
            .iter()
            .filter_map(as_obj)
            .collect()
    } else {
        zz_asks::survivors(game)
    };
    for mut player in players {
        if flag(&player, "watching") {
            continue;
        }
        match whole(&player, "life") {
            1 if GAME.own(game) & 8 != 0 => {
                game.call("stand_up", vslice![player]);
            }
            1 => life::revive(game, &mut player, None),
            2 if flag(&config, "respawn_on_wave_end") => {
                life::rescue(game, &mut player);
            }
            _ => {}
        }
        if crate::zz_survivor::is_up(&player)
            && let Some(mut health) = obj(&player, "health")
        {
            let hp = (num(&health, "health") + num(&config, "breather_heal"))
                .min(num(&health, "max_health"));
            health.set("health", &hp.to_variant());
        }
    }
    restock(survival);
}

fn restock(survival: &mut Obj) -> i64 {
    if SURVIVAL.own(survival) & 64 != 0 {
        return survival.call("restock", &[]).to();
    }
    caches::restock(survival)
}

fn line(survival: &mut Obj, clock: &Obj, index: i64, finished: bool) -> GString {
    let style = whole(clock, "style");
    let count = whole(clock, "count");
    if finished {
        if SURVIVAL.own(survival) & 512 != 0 {
            return survival.call("_won_line", &[]).to();
        }
        let seconds = whole(clock, "elapsed");
        return GString::from(&match style {
            0 => format!("held through {count} waves"),
            1 => format!("lived through {count} nights"),
            _ => format!("held out for {}:{:02}", seconds / 60, seconds % 60),
        });
    }
    if index <= 1 {
        if SURVIVAL.own(survival) & 128 != 0 {
            return survival.call("_opening_line", &[]).to();
        }
        return GString::from(&match style {
            0 => format!("{count} waves are coming. Find the doors, the caches and each other."),
            1 => format!(
                "Night falls in {} seconds. Get ready.",
                whole(clock, "first_quiet_seconds")
            ),
            _ => "Here they come.".to_owned(),
        });
    }
    let cleared = index - 1;
    if SURVIVAL.own(survival) & 256 != 0 {
        return survival.call("_cleared_line", vslice![cleared]).to();
    }
    GString::from(&if style == 1 {
        format!("Dawn. Night {cleared} is over: the caches are full, mend what they broke.")
    } else {
        format!(
            "Wave {cleared} cleared. {} seconds: restock at the caches, mend the barricades.",
            whole(clock, "quiet_seconds")
        )
    })
}

fn stage(survival: &mut Obj, stage: i64, index: i64) {
    if SURVIVAL.own(survival) & 1 != 0 {
        survival.call("_on_stage", vslice![stage, index]);
        return;
    }
    let (Some(mut game), Some(mut clock)) = (obj(survival, "game"), obj(survival, "waves")) else {
        return;
    };
    let Some(mut horde) = obj(&game, "horde") else {
        return;
    };
    let style = whole(&clock, "style");
    if stage == 1 || stage == 3 {
        waves::pace(&mut horde, false, false, false);
        set_twist(survival, &mut horde, StringName::default());
        if index > 1 || stage == 3 {
            let cleared_now = (whole(survival, "cleared") + 1).to_variant();
            survival.set("cleared", &cleared_now);
        }
    }
    match stage {
        1 => {
            if index > 1 {
                if style == 0 {
                    if flag(&clock, "overtime") {
                        waves::stragglers(&mut horde, 30.);
                    }
                } else {
                    waves::dawn(&mut horde, 30.);
                }
                breather(survival, &mut game);
                if let Some(mut boxes) = obj(&game, "boxes") {
                    if BOXES.own(&boxes) != 0 {
                        boxes.call("end_round", &[]);
                    } else {
                        crate::zz_small_ticks::end_round(&mut boxes);
                    }
                }
            } else {
                restock(survival);
            }
            let notice = line(survival, &clock, index, false);
            game.emit_signal("notice", vslice![notice]);
            if index > 1 {
                wave_event(&mut game, index - 1, true);
            }
        }
        2 => {
            if !flag(&horde, "_populated") || HORDE.own(&horde) != 0 {
                horde.call("populate_map", &[]);
            }
            if style == 0 {
                begin(survival, &mut game, &mut horde, &mut clock, index);
                return;
            }
            horde.set(
                "intensity",
                &crate::director_waves::strength(&clock).to_variant(),
            );
            waves::pace(&mut horde, true, false, true);
            let count = whole(&clock, "count");
            let notice = if style != 1 {
                "Here they come.".to_owned()
            } else if index < count {
                format!("Night {index} of {count}. Hold on until dawn.")
            } else {
                "The last night. Hold on until dawn.".to_owned()
            };
            game.emit_signal("notice", vslice![notice]);
        }
        3 => {
            wave_event(&mut game, whole(&clock, "count"), true);
            let why = line(survival, &clock, index, true);
            if GAME.own(&game) & 4 != 0 {
                game.call("survival_finished", vslice![why]);
            } else {
                map_events::decide(&mut game, true, &why);
            }
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimZzWaves {
    #[func]
    fn stage_changed(&self, stage_id: i64, index: i64, mut survival: Obj) {
        stage(&mut survival, stage_id, index)
    }
    #[func]
    fn restock(mut survival: Obj) -> i64 {
        restock(&mut survival)
    }
}
