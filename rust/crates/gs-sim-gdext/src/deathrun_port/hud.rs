//! Round HUD. Trap names and button positions come from the course document. The server
//! clock and the user's weapon prediction are separate sources of truth.
use super::Obj;
use super::draw::GSSimDeathrunDraw;
use crate::game_frame::{float, num, obj};
use crate::game_hud::label;
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{ColorRect, Control, Label, Node3D};
use godot::prelude::*;

pub(crate) fn process(mut hud: Obj, delta: f64) {
    let player = obj(&hud, "player");
    let blind = player.as_ref().is_some_and(|p| flag(p, "blinded"));
    if let Ok(mut overlay) = hud.get("blind_overlay").try_to::<Gd<ColorRect>>() {
        let mut colour = overlay.get_modulate();
        let step = delta.max(0.0) as f32 * 4.0;
        colour.a += ((if blind { 1.0 } else { 0.0 }) - colour.a).clamp(-step, step);
        if overlay.get_modulate() != colour {
            overlay.set_modulate(colour);
        }
        if overlay.is_visible() != (colour.a > 0.0) {
            overlay.set_visible(colour.a > 0.0);
        }
    }
    let Some(game) =
        obj(&hud, "game").filter(|g| !g.get("config").is_nil() && !hud.get("_root").is_nil())
    else {
        return;
    };
    let phase = whole(&game, "phase");
    let sides = game.get("sides").to::<AnyDictionary>();
    let side = player
        .as_ref()
        .map_or(0, |p| super::side_of(&sides, &p.get("player_id")));
    let players = game.get("players").to::<AnyDictionary>();
    let playable = if flag(&game, "authoritative") {
        players.len() >= 2
    } else {
        flag(&game, "remote_playable")
    };
    let left = match phase {
        1 => {
            obj(&game, "config").map_or(0.0, |c| num(&c, "countdown_seconds"))
                - num(&game, "phase_elapsed")
        }
        2 | 3 => {
            crate::round_clock::limit(&game, "course_doc", "round_seconds", "dr_round_seconds")
                - num(&game, "run_elapsed")
        }
        _ => 0.0,
    }
    .max(0.0);
    let seconds = left.ceil() as i64;
    let clock = if !playable || phase == 0 {
        String::new()
    } else if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    let key = hud.get("_use_label").to::<GString>();
    let line = if !playable {
        "waiting for players".to_owned()
    } else {
        match phase {
            1 if side == 2 => "find your first button".to_owned(),
            1 => "the gate drops soon".to_owned(),
            2 if player.as_ref().is_some_and(|p| flag(p, "watching")) => {
                "you joined mid-round — watching".to_owned()
            }
            2 if side == 2 => format!("press {key} at a button while they are in its trap"),
            2 => format!("{:.1} s", num(&game, "run_elapsed")),
            3 if player.as_ref().is_some_and(|p| flag(p, "at_end")) => {
                "at the end — finish it".to_owned()
            }
            3 if side == 2 => "called to the end".to_owned(),
            3 => "somebody made it — run".to_owned(),
            _ => "between rounds".to_owned(),
        }
    };
    if let Some(mut strip) = obj(&hud, "strip") {
        strip.call(
            "show_clock",
            vslice![GString::from(&clock), left <= 10.0, GString::from(&line)],
        );
    }
    let stage = obj(&game, "stage");
    let doc = stage
        .as_ref()
        .map(|s| s.get("doc").to::<AnyDictionary>())
        .unwrap_or_else(crate::any_dict::no_dict);
    let name = doc
        .get("name")
        .map(|v| v.stringify().to_string())
        .unwrap_or_default();
    label(&hud, "_course", &name);
    let role = if phase == 0 {
        ""
    } else {
        match side {
            1 => "RUNNER",
            2 => "ACTIVATOR",
            _ => "",
        }
    };
    label(&hud, "_role", role);
    if whole(&hud, "_shown_side") != side
        && let Ok(mut role) = hud.get("_role").try_to::<Gd<Label>>()
    {
        hud.set("_shown_side", &side.to_variant());
        let colour = match side {
            1 => Color::from_rgb(0.32, 0.58, 0.90),
            2 => Color::from_rgb(0.88, 0.30, 0.26),
            _ => Color::from_rgb(0.7, 0.7, 0.7),
        };
        role.add_theme_color_override("font_color", colour.lerp(Color::WHITE, 0.25));
    }
    let alive = player
        .as_ref()
        .filter(|p| obj(p, "health").is_none_or(|hp| flag(&hp, "alive")));
    if let Some(mut vitals) = obj(&hud, "vitals") {
        let health = alive
            .filter(|p| flag(p, "at_end"))
            .and_then(|p| obj(p, "health"));
        vitals.set("visible", &health.is_some().to_variant());
        if let Some(hp) = health {
            vitals.call(
                "show_vitals",
                vslice![num(&hp, "health"), num(&hp, "max_health")],
            );
        }
    }
    let draw = alive.filter(|_| !blind);
    let weapons = hud.get("weapons_fn").to::<Callable>();
    let rig = if draw.is_some() && weapons.is_valid() {
        weapons.callv(&VarArray::new()).try_to::<Obj>().ok()
    } else {
        None
    };
    if let Some(mut ammo) = obj(&hud, "ammo") {
        ammo.set(
            "visible",
            &rig.as_ref()
                .is_some_and(|r| {
                    obj(r, "arsenal").is_some_and(|a| !crate::held_slot::current_def(&a).is_nil())
                })
                .to_variant(),
        );
    }
    crate::game_hud::weapon(&hud, rig, false);
    let who = crate::sides::GSSimSides::new_gd();
    let count = |side: i64, remote: &str| {
        let remote = whole(&game, remote);
        if !flag(&game, "authoritative") && remote >= 0 {
            remote
        } else {
            who.bind().up_on(players.clone(), sides.clone(), side)
        }
    };
    let running = count(1, "remote_runners");
    let pressing = count(2, "remote_activators");
    let field = running * 1000 + pressing;
    if whole(&hud, "_field_count") != field {
        hud.set("_field_count", &field.to_variant());
        label(
            &hud,
            "_field",
            &format!("{running} running · {pressing} at the buttons"),
        );
    }
    traps(
        &hud,
        &game,
        stage,
        draw.filter(|p| side == 2 && !flag(p, "at_end") && (1..=2).contains(&phase)),
        key,
    );
    bar(&hud, &doc, draw.filter(|_| side == 1 && phase != 0));
    let shout = num(&hud, "_shout_for");
    if shout > 0.0 {
        hud.set("_shout_for", &(shout - delta).to_variant());
        if shout <= delta {
            label(&hud, "_shout", "");
        }
    }
}

fn traps(hud: &Obj, game: &Obj, stage: Option<Obj>, player: Option<&Obj>, key: GString) {
    let Some(mut prompt) = obj(hud, "prompt") else {
        return;
    };
    let (Some(mut stage), Some(player), Some(config)) = (stage, player, obj(game, "config")) else {
        label(hud, "_traps", "");
        if prompt.get("words").booleanize() {
            prompt.call("clear", &[]);
        }
        return;
    };
    let target = super::world::button(&mut stage, player, &config).unwrap_or(-1);
    let tick = whole(game, "_tick");
    let rate = whole(&stage, "tick_rate").max(1) as f64;
    let fired = stage.get("fired").to::<PackedInt32Array>();
    let rows = stage.get("traps").to::<AnyArray>();
    let mut lines = Vec::with_capacity(rows.len());
    let mut current = None;
    for (index, row) in rows.iter_shared().enumerate() {
        let Some(spec) = row
            .to::<AnyDictionary>()
            .get("spec")
            .map(|v| v.to::<AnyDictionary>())
        else {
            continue;
        };
        let name = spec.get("name").map(|v| v.stringify()).unwrap_or_default();
        let cooldown = spec.get("cooldown").map_or(0.0, |v| float(&v));
        let timing = spec
            .get("timing")
            .map(|v| v.to::<AnyDictionary>())
            .unwrap_or_else(crate::any_dict::no_dict);
        let seconds = |key: &str| timing.get(key).map_or(0.0, |v| float(&v));
        let duration = if seconds("hold") < 0.0 {
            f64::INFINITY
        } else {
            seconds("delay") + seconds("out") + seconds("hold") + seconds("back")
        };
        let ready = fired.get(index).is_some_and(|start| {
            start < 0
                || (cooldown > 0.0
                    && (tick - i64::from(start)) as f64 / rate >= cooldown.max(duration))
        });
        lines.push(format!("{name}  {}", if ready { "●" } else { "○" }));
        if target == index as i64 {
            current = Some((name, ready));
        }
    }
    label(hud, "_traps", &lines.join("\n"));
    if let Some((name, ready)) = current {
        let theme = if ready {
            Variant::nil()
        } else {
            hud.get("_spent_theme")
        };
        if prompt.get("theme") != theme {
            prompt.set("theme", &theme);
        }
        if ready {
            prompt.call("show_prompt", vslice![name, key]);
        } else {
            prompt.call(
                "show_prompt",
                &[GString::from(&format!("{name} — spent")).to_variant()],
            );
        }
    } else if prompt.get("words").booleanize() {
        prompt.call("clear", &[]);
    }
}

fn bar(hud: &Obj, doc: &AnyDictionary, player: Option<&Obj>) {
    let (Ok(mut back), Ok(mut fill)) = (
        hud.get("_bar_back").try_to::<Gd<Control>>(),
        hud.get("_bar_fill").try_to::<Gd<ColorRect>>(),
    ) else {
        return;
    };
    let player = player
        .filter(|_| !doc.is_empty())
        .and_then(|player| player.clone().try_cast::<Node3D>().ok());
    back.set_visible(player.is_some());
    fill.set_visible(player.is_some());
    let Some(player) = player else {
        return;
    };
    let point = |id: &str| {
        doc.get(id)
            .and_then(|v| v.to::<AnyDictionary>().get("at"))
            .map(|v| v.to::<Vector3>())
            .unwrap_or_default()
    };
    let start = point("start");
    let line = point("finish") - start;
    let finished = player.get("finished").booleanize();
    let fraction = if finished {
        1.0
    } else {
        ((player.get_global_position() - start).dot(line) / line.length_squared().max(0.01))
            .clamp(0.0, 1.0)
    };
    fill.set("offset_right", &(-150.0 + 300.0 * fraction).to_variant());
    fill.set_color(if finished {
        Color::from_rgba(0.98, 0.80, 0.30, 0.95)
    } else {
        Color::from_rgba(0.40, 0.72, 0.95, 0.9)
    });
}

#[godot_api(secondary)]
impl GSSimDeathrunDraw {
    /// The crosshair's `alive_source`, asked every frame: whether the player this HUD follows lives.
    #[func]
    fn viewer_alive(hud: Obj) -> bool {
        static PLAYER: Stock = Stock::new("dr_player.gd", &["is_alive"]);
        obj(&hud, "player").is_some_and(|mut player| {
            if PLAYER.own(&player) != 0 {
                player.call("is_alive", &[]).booleanize()
            } else {
                obj(&player, "health").is_none_or(|health| flag(&health, "alive"))
            }
        })
    }
}
