//! Zombie Zone's ordered reach and holdout objectives.
use super::{GSSimZzRules, Obj, num, obj};
use crate::stock::Stock;
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_objective_used",
        "_finish_objective",
        "_finish_use",
        "open_gate",
    ],
);
static MAP: Stock = Stock::new("zz_map.gd", &["open_gate"]);
static HORDE: Stock = Stock::new("zz_horde.gd", &["panic", "open_gate"]);
static CLIENT: Stock = Stock::new("zz_client.gd", &["_on_objective"]);
static HUD: Stock = Stock::new("gs_game_hud.gd", &["shout"]);

fn objective(world: &Obj, index: i64) -> Option<VarDictionary> {
    world
        .get("map_doc")
        .to::<VarDictionary>()
        .get("objectives")?
        .try_to::<AnyArray>()
        .ok()?
        .get(usize::try_from(index).ok()?)?
        .try_to()
        .ok()
}

fn holding(row: &VarDictionary) -> f64 {
    row.get("holdout").map_or(0.0, |v| super::real(&v))
}

fn message(row: &VarDictionary) -> GString {
    row.get("message")
        .map_or_else(GString::new, |v| v.stringify())
}

pub(crate) fn used(game: &mut Obj, index: i64) {
    if GAME.own(game) & 1 != 0 {
        game.call("_objective_used", &vslice![index]);
    } else {
        GSSimZzRules::objective_used(game.clone(), index);
    }
}

pub(crate) fn finish_hold(game: &mut Obj, index: i64) -> bool {
    if !GAME.extends(game) || GAME.own(game) & 4 != 0 {
        return false;
    }
    used(game, index);
    true
}

pub(crate) fn finish(game: &mut Obj, index: i64) {
    if GAME.own(game) & 2 != 0 {
        game.call("_finish_objective", &vslice![index]);
    } else {
        GSSimZzRules::finish_objective(game.clone(), index);
    }
}

fn state(game: &mut Obj, index: i64, value: &str, until: Option<f64>) {
    let mut states = game.get("objective_states").to::<Array<StringName>>();
    if index < 0 || index as usize >= states.len() {
        return;
    }
    let state = StringName::from(value);
    states.set(index as usize, &state);
    if let Some(until) = until {
        let mut progress = game.get("objective_progress").to::<Array<f64>>();
        progress.set(index as usize, until);
    }
    game.emit_signal("objective_changed", &vslice![index, state]);
}

#[godot_api(secondary)]
impl GSSimZzRules {
    #[func]
    fn current_objective(game: Obj) -> i64 {
        crate::zz_asks::current_objective(&game)
    }

    #[func]
    fn objective_used(mut game: Obj, index: i64) {
        let Some(row) = objective(&game, index) else {
            return;
        };
        let holdout = holding(&row);
        if holdout <= 0.0 {
            finish(&mut game, index);
            return;
        }
        let until = crate::zz_asks::now(&game) + holdout;
        state(&mut game, index, "holding", Some(until));
        if row.get("panic").is_none_or(|v| v.booleanize())
            && let Some(mut horde) = obj(&game, "horde")
        {
            if !HORDE.extends(&horde) || HORDE.own(&horde) & 1 != 0 {
                horde.call("panic", &vslice![holdout]);
            } else {
                Self::horde_panic(horde.clone(), holdout);
            }
            if holdout >= 90.0 {
                horde.call_deferred("spawn_brute", &[]);
            }
        }
        let mut text = message(&row);
        if text.is_empty() {
            let seconds = holdout as i64;
            text = GString::from(&format!(
                "Hold out for {}:{:02}!",
                seconds / 60,
                seconds % 60
            ));
        }
        game.emit_signal("notice", &vslice![text]);
    }

    #[func]
    fn finish_objective(mut game: Obj, index: i64) {
        let Some(row) = objective(&game, index) else {
            return;
        };
        state(&mut game, index, "done", None);
        let gates = row
            .get("opens")
            .and_then(|v| v.try_to::<PackedStringArray>().ok())
            .unwrap_or_default();
        for gate in gates.as_slice() {
            if GAME.own(&game) & 8 != 0 {
                game.call("open_gate", &vslice![gate]);
            } else {
                Self::open_gate(game.clone(), gate.clone());
            }
        }
        let text = if holding(&row) > 0.0 {
            GString::from("Done. Move!")
        } else {
            message(&row)
        };
        if !text.is_empty() {
            game.emit_signal("notice", &vslice![text]);
        }
    }

    #[func]
    fn open_gate(mut game: Obj, gate: GString) {
        if let Some(mut map) = obj(&game, "map") {
            if !MAP.extends(&map) || MAP.own(&map) != 0 {
                map.call("open_gate", &vslice![gate]);
            } else {
                Self::clear_gate(map, gate.clone());
            }
        }
        if let Some(mut horde) = obj(&game, "horde") {
            if !HORDE.extends(&horde) || HORDE.own(&horde) & 2 != 0 {
                horde.call("open_gate", &vslice![gate]);
            } else {
                Self::horde_gate(horde, gate.clone());
            }
        }
        game.emit_signal("gate_opened", &vslice![gate]);
    }

    #[func]
    pub(crate) fn clear_gate(map: Obj, gate: GString) {
        let mut gates = map.get("_gates").to::<VarDictionary>();
        let Some(row) = gates
            .get(&gate)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            return;
        };
        gates.remove(&gate);
        if let Some(mut body) = row
            .get("body")
            .and_then(|v| v.try_to::<Gd<Node>>().ok())
            .filter(Gd::is_instance_valid)
        {
            if let Ok(mut host) = map.try_cast::<Node>() {
                host.remove_child(&body);
            }
            body.queue_free();
        }
        if let Some(drawn) = row.get("drawn").and_then(|v| v.try_to::<AnyArray>().ok()) {
            for item in drawn.iter_shared() {
                if let Ok(mut node) = item.try_to::<Gd<Node>>()
                    && node.is_instance_valid()
                {
                    node.queue_free();
                }
            }
        }
    }

    #[func]
    fn horde_gate(mut horde: Obj, gate: GString) {
        let mut gates = horde.get("open_gates").to::<PackedStringArray>();
        if gates.as_slice().contains(&gate) {
            return;
        }
        gates.push(&gate);
        horde.set("open_gates", &gates.to_variant());
        horde.call("rebuild_navigation", &[]);
    }

    #[func]
    fn horde_panic(mut horde: Obj, seconds: f64) {
        let now = num(&horde, "_time");
        let until = num(&horde, "_panic_until").max(now + seconds);
        horde.set("_panic_until", &until.to_variant());
        horde.set("_next_panic_mob", &(now + 2.0).to_variant());
    }

    #[func]
    fn objective_changed(&self, index: i64, state: StringName, client: Obj) {
        let code = match state.to_string().as_str() {
            "holding" => 1,
            "done" => 2,
            _ => 0,
        };
        self.objective_received(index, code, client);
    }

    #[func]
    fn objective_received(&self, index: i64, state: i64, mut client: Obj) {
        if CLIENT.own(&client) != 0 {
            client.call("_on_objective", &vslice![index, state]);
        } else {
            Self::objective_notice(client, index, state);
        }
    }

    #[func]
    fn objective_notice(client: Obj, index: i64, state: i64) {
        if let Some(mut audio) = obj(&client, "audio") {
            play(&mut audio);
            if state == 1 {
                crate::zz_music::set(&mut audio, &StringName::from("music_horde"));
            } else if state == 2 && client.get("_brutes").to::<i64>() == 0 {
                crate::zz_music::set(&mut audio, &StringName::default());
            }
        }
        let Some(mut hud) = obj(&client, "hud") else {
            return;
        };
        let Some(row) = obj(&client, "game").and_then(|game| objective(&game, index)) else {
            return;
        };
        let label = row
            .get("label")
            .map_or_else(GString::new, |v| v.stringify());
        let text = GString::from(&format!(
            "{label}: {}",
            if state == 1 { "HOLD OUT" } else { "DONE" }
        ));
        if !HUD.extends(&hud) || HUD.own(&hud) != 0 {
            hud.call("shout", &vslice![text, 2.5]);
        } else if let Some(mut shout) = obj(&hud, "_shout") {
            shout.set("text", &text.to_variant());
            hud.set("_shout_for", &2.5f64.to_variant());
        }
    }
}

fn play(audio: &mut Obj) {
    let id = StringName::from("objective");
    #[cfg(feature = "audio")]
    if let Some(manager) = obj(audio, "manager")
        && let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        desk.bind().start(id, Vector3::ZERO, false, 1.0, 1.0);
        return;
    }
    audio.call("play", &vslice![id]);
}
