//! Shared reliable controls. Taunt clocks, sound choice and bot hearing use the
//! same tick for a player's request and a forced taunt.
use super::{Obj, Stock, flag, obj};
use crate::{game_frame::num, net_glue::whole};
use godot::prelude::*;
static HS: Stock = Stock::new(
    "hs_game_play.gd",
    &["toggle_flashlight", "taunt", "_on_taunt_due"],
);
static MM: Stock = Stock::new("mm_game_use.gd", &["toggle_flashlight"]);
static DR: Stock = Stock::new("dr_game.gd", &["toggle_flashlight"]);
static PH: Stock = Stock::new(
    "ph_game.gd",
    &["toggle_flashlight", "taunt", "_on_taunt_due"],
);
static TAUNTS: Stock = Stock::new(
    "gs_prop_taunts.gd",
    &["may_taunt", "taunt", "_quiet", "ready_in"],
);
fn person(game: &Obj, id: &StringName) -> Option<Obj> {
    game.get("players")
        .to::<VarDictionary>()
        .get(id)?
        .try_to()
        .ok()
}
fn alive(player: &Obj) -> bool {
    static HS_PLAYER: Stock = Stock::new("hs_player.gd", &["is_alive"]);
    static MM_PLAYER: Stock = Stock::new("mm_player.gd", &["is_alive"]);
    static DR_PLAYER: Stock = Stock::new("dr_player.gd", &["is_alive"]);
    static PH_PLAYER: Stock = Stock::new("ph_player.gd", &["is_alive"]);
    if [&HS_PLAYER, &MM_PLAYER, &PH_PLAYER, &DR_PLAYER]
        .iter()
        .any(|s| s.extends(player) && s.own(player) != 0)
    {
        return player.clone().call("is_alive", &[]).booleanize() && !flag(player, "watching");
    }
    obj(player, "health").is_none_or(|health| flag(&health, "alive")) && !flag(player, "watching")
}
pub(crate) fn light(game: &mut Obj, id: &StringName) -> bool {
    if [&HS, &MM, &PH, &DR]
        .into_iter()
        .any(|stock| stock.extends(game) && stock.own(game) & 1 != 0)
    {
        return game.call("toggle_flashlight", vslice![*id]).booleanize();
    }
    let Some(mut player) = person(game, id).filter(alive) else {
        return false;
    };
    let Some(cfg) =
        obj(game, "flashlight_config").or_else(|| game.call("flashlight_conf", &[]).try_to().ok())
    else {
        return false;
    };
    let maps = cfg.get("allowed_maps").to::<PackedStringArray>();
    let name = game
        .get(if DR.extends(game) {
            "course_doc"
        } else {
            "map_doc"
        })
        .to::<VarDictionary>()
        .get("id")
        .map_or_else(GString::new, |v| v.stringify());
    if !flag(&cfg, "enabled") || (!maps.is_empty() && !maps.as_slice().contains(&name)) {
        return false;
    }
    let flashlight = (!flag(&player, "flashlight")).to_variant();
    player.set("flashlight", &flashlight);
    true
}
fn played(
    game: &mut Obj,
    taunts: &mut Obj,
    id: &StringName,
    now: f64,
    key: &StringName,
    forced: bool,
    seed: i64,
) -> Option<(StringName, i64)> {
    if !TAUNTS.extends(taunts) || TAUNTS.own(taunts) != 0 {
        if !forced {
            let result = taunts
                .call("may_taunt", vslice![*id, now])
                .try_to::<Obj>()
                .ok()?;
            if !flag(&result, "ok") {
                let error = obj(&result, "error")?;
                game.emit_signal("refused", vslice![*id, error.get("message")]);
                return None;
            }
        }
        let row = taunts
            .call("taunt", vslice![*id, now, *key, forced, seed])
            .try_to::<VarDictionary>()
            .ok()?;
        if row.is_empty() {
            return None;
        }
        return Some((row.at("id").to(), row.at("points").to()));
    }
    let catalogue = taunts.get("catalogue").to::<VarDictionary>();
    if catalogue.is_empty() {
        if !forced {
            game.emit_signal("refused", vslice![*id, "This server has no taunts."]);
        }
        return None;
    }
    let mut state = taunts.get("_state").to::<VarDictionary>();
    let mut row = state
        .get(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if row.is_empty() {
        row =
            vdict! {"anchor"=>Vector3::ZERO,"since"=>now,"last"=>f64::NEG_INFINITY,"length"=>0f64};
        state.set(id, &row);
    }
    if !forced {
        let wait =
            row.at("last").to::<f64>() + row.at("length").to::<f64>() + num(taunts, "cooldown")
                - now;
        if wait > 0. {
            game.emit_signal(
                "refused",
                vslice![
                    *id,
                    GString::from(format!("Wait {wait:.1} s to taunt again.").as_str())
                ],
            );
            return None;
        }
    }
    let selected = if key.is_empty() || !catalogue.contains_key(key) {
        let order = taunts.get("order").to::<Array<StringName>>();
        if order.is_empty() {
            return None;
        }
        let hash = GString::from(format!("{seed}:{id}").as_str()).hash_u32() >> 7;
        order.at(hash as usize % order.len())
    } else {
        key.clone()
    };
    let entry = catalogue.get(&selected)?.try_to::<VarDictionary>().ok()?;
    row.set("last", now);
    row.set("length", &entry.at("seconds"));
    if forced || flag(taunts, "voluntary_resets_clock") {
        row.set("since", now);
    }
    let points = whole(
        taunts,
        if forced {
            "points_forced"
        } else {
            "points_voluntary"
        },
    );
    Some((entry.at("id").to(), points))
}
pub(crate) fn hear(game: &Obj, id: &StringName, hide: bool) {
    let Some(mut bots) = obj(game, "bots") else {
        return;
    };
    static HB: Stock = Stock::new("hs_bots_survey.gd", &["on_taunted", "_shout"]);
    static PB: Stock = Stock::new("ph_bots_survey.gd", &["on_taunted"]);
    let stock = if hide { &HB } else { &PB };
    if !stock.extends(&bots) || stock.own(&bots) != 0 {
        bots.call("on_taunted", vslice![*id]);
        return;
    }
    let Some(state) = person(game, id)
        .and_then(|p| obj(&p, "controller"))
        .and_then(|c| obj(&c, "state"))
    else {
        return;
    };
    let at = crate::fps_state::get(&state, "position").to::<Vector3>();
    let now = whole(game, "_tick") as f64 / whole(game, "tick_rate").max(1) as f64;
    if hide {
        #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
        if let Ok(mut ears) = bots
            .get("_ears")
            .try_to::<Gd<crate::hide_seek_port::GSSimHideTick>>()
        {
            ears.bind_mut().shout(at, id.clone(), now, false);
        }
    } else {
        let n = whole(&bots, "_taunt_serial") + 1;
        bots.set("_taunt_serial", &n.to_variant());
        bots.get("_taunts").call(
            "append",
            vslice![vdict! {"at"=>at,"by"=>id,"t"=>now,"n"=>n}],
        );
    }
}
fn progress(game: &Obj, id: &StringName, forced: bool) {
    let Some(mut progress) = obj(game, "progress") else {
        return;
    };
    static HS: Stock = Stock::new("hs_progress.gd", &["on_taunted"]);
    static PH: Stock = Stock::new("ph_progress.gd", &["on_taunted"]);
    let stock = if HS.extends(&progress) { &HS } else { &PH };
    if stock.own(&progress) != 0 || !stock.extends(&progress) {
        progress.call("on_taunted", vslice![*id, forced]);
        return;
    }
    let stat = progress
        .get(if forced { "FORCED_TAUNTS" } else { "TAUNTS" })
        .to::<StringName>();
    #[cfg(feature = "rank")]
    if crate::stat_tally::tracker::record(&mut progress, id, &stat, 1., &VarDictionary::new())
        .is_some()
    {
        return;
    }
    progress.call("record", vslice![*id, stat]);
}
pub(crate) fn taunt(
    game: &mut Obj,
    id: &StringName,
    key: &StringName,
    forced: bool,
    now: f64,
) -> bool {
    let hide = HS.extends(game);
    let stock = if hide { &HS } else { &PH };
    let hooks = stock.own(game);
    if forced && hooks & 4 != 0 {
        game.call("_on_taunt_due", vslice![*id, now]);
        return true;
    }
    if !forced && hooks & 2 != 0 {
        return game.call("taunt", vslice![*id, *key]).booleanize();
    }
    let Some(mut player) = person(game, id) else {
        return false;
    };
    if !forced {
        if !alive(&player)
            || game
                .get("sides")
                .to::<VarDictionary>()
                .get(id)
                .is_none_or(|v| v.to::<i64>() != 1)
        {
            return false;
        }
        if whole(game, "phase") != 2 {
            let why = if hide {
                "Taunts start when the seekers are let go."
            } else {
                "Taunts start when the hunters are let go."
            };
            game.emit_signal("refused", vslice![*id, why]);
            return false;
        }
    }
    let Some(mut taunts) = obj(game, "taunts") else {
        return false;
    };
    let seed = whole(game, "_tick")
        + if forced {
            whole(&player, "entity_id") % 997
        } else {
            0
        };
    let Some((sound, points)) = played(game, &mut taunts, id, now, key, forced, seed) else {
        return false;
    };
    let points_now = (whole(&player, "points") + points).to_variant();
    player.set("points", &points_now);
    player.set("taunting_id", &sound.to_variant());
    progress(game, id, forced);
    game.emit_signal("taunted", vslice![*id, sound, forced]);
    if hide {
        hear(game, id, true);
    }
    true
}
