//! The four round HUDs share the same score strip, blind fade and timed shout.
use super::{Obj, child, label};
use crate::game_frame::{float, num};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{ColorRect, Control, Os, StyleBoxFlat};
use godot::prelude::*;

mod hunters;
mod wipeout;
static PH: Stock = Stock::new(
    "ph_hud.gd",
    &[
        "present_blind",
        "is_blind",
        "is_blindfolded",
        "_key",
        "_draw_vitals",
        "_draw_ammo",
        "_draw_hints",
        "_draw_meter",
        "_rig",
        "_weapon_hint",
    ],
);
static HS: Stock = Stock::new(
    "hs_hud.gd",
    &[
        "present_blind",
        "is_blind",
        "is_blindfolded",
        "_key",
        "_draw_disc",
        "_draw_hints",
        "_draw_meter",
        "_draw_seen",
        "_draw_door_prompt",
        "_door_words",
    ],
);
static MM: Stock = Stock::new(
    "mm_hud.gd",
    &[
        "present_blind",
        "is_blind",
        "role_of",
        "_key",
        "_draw_disc",
        "_draw_hints",
        "_draw_meter",
        "_draw_weapon_icon",
        "_draw_door_prompt",
        "_door_words",
    ],
);
static WO: Stock = Stock::new(
    "wo_hud.gd",
    &[
        "present_blind",
        "is_blind",
        "_phase_line",
        "_draw_progress",
        "_feel_damage",
        "_draw_ammo",
        "_cluster_left",
        "_apply_touch_layout",
    ],
);
static BASE: Stock = Stock::new("gs_game_hud.gd", &["tick_shout", "shout"]);
static SCORE: Stock = Stock::new(
    "gs_score_strip.gd",
    &["show_clock", "show_scores", "hide_scores"],
);
static PROMPT: Stock = Stock::new("gs_key_prompt.gd", &["show_prompt", "clear"]);

#[derive(Copy, Clone, PartialEq)]
enum Kind {
    Prop,
    Hide,
    Murder,
    Course,
}

fn whole(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
fn visible(o: &Obj, key: &str, on: bool) {
    if let Some(mut control) = child(o, key)
        && flag(&control, "visible") != on
    {
        control.set("visible", &on.to_variant());
    }
}
fn change(widget: &mut Gd<Control>, fields: &[(&str, Variant)]) {
    if fields.iter().any(|(key, value)| widget.get(*key) != *value) {
        for (key, value) in fields {
            widget.set(*key, value);
        }
        widget.queue_redraw();
    }
}

fn fade(hud: &Obj, key: &str, shown: bool, delta: f64) {
    let Ok(mut overlay) = hud.get(key).try_to::<Gd<ColorRect>>() else {
        return;
    };
    let mut tint = overlay.get_modulate();
    let target = if shown { 1.0 } else { 0.0 };
    if tint.a == target && overlay.is_visible() == shown {
        return;
    }
    let step = delta.max(0.0) as f32 * 4.0;
    tint.a += (target - tint.a).clamp(-step, step);
    overlay.set_modulate(tint);
    overlay.set_visible(tint.a > 0.0);
}

fn timer(hud: &mut Obj, key: &str, line: &str, delta: f64) {
    let left = num(hud, key);
    if left > 0.0 {
        hud.set(key, &(left - delta).to_variant());
        if left <= delta {
            label(hud, line, "");
        }
    }
}

fn clock(seconds: f64) -> String {
    let secs = seconds.max(0.0).ceil() as i64;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn limit(game: &Obj, config: &Obj, kind: Kind, first: bool) -> f64 {
    let (field, cvar) = match (kind, first) {
        (Kind::Prop, true) => ("hide_seconds", "ph_hide_seconds"),
        (Kind::Prop, false) => ("round_seconds", "ph_round_seconds"),
        (Kind::Hide, true) => ("hide_seconds", "hs_hide_seconds"),
        (Kind::Hide, false) => ("round_seconds", "hs_round_seconds"),
        (Kind::Murder, true) => ("grace_seconds", "mm_grace_seconds"),
        (Kind::Murder, false) => ("round_seconds", "mm_round_seconds"),
        (Kind::Course, _) => ("course_seconds", "wo_course_seconds"),
    };
    #[cfg(feature = "survivors")]
    if kind == Kind::Hide && !first {
        return crate::round_clock::hide_seek_limit(
            game,
            &game
                .get("MAP_TUNING")
                .try_to::<VarDictionary>()
                .unwrap_or_default(),
        );
    }
    let doc = if kind == Kind::Course {
        "course_doc"
    } else {
        "map_doc"
    };
    let cap = num(config, field);
    if game
        .get("start_changes")
        .to::<VarDictionary>()
        .contains_key(cvar)
    {
        return cap;
    }
    let asked = game
        .get(doc)
        .to::<VarDictionary>()
        .get(field)
        .map_or(0.0, |v| float(&v));
    if asked > 0.0 { cap.min(asked) } else { cap }
}

struct Frame {
    hud: Obj,
    game: Obj,
    config: Obj,
    player: Option<Obj>,
    kind: Kind,
    hooks: u32,
    phase: i64,
    side: i64,
    live: bool,
    folded: bool,
    blind: bool,
    touch: bool,
    playable: bool,
    left: f64,
}

impl Frame {
    fn key(&mut self, action: &str) -> String {
        let id = StringName::from(action);
        if self.hooks & 8 != 0 && self.kind != Kind::Course {
            return self.hud.call("_key", &[id.to_variant()]).to_string();
        }
        let reader = self.hud.get("key_fn").to::<Callable>();
        if reader.is_valid() {
            super::keys::said(&self.hud, &reader, action, &[id.to_variant()]).to_string()
        } else {
            action.to_owned()
        }
    }

    fn prompt(&mut self, words: &str, key: &str) {
        let Ok(mut prompt) = self.hud.get("prompt").try_to::<Gd<Control>>() else {
            return;
        };
        if PROMPT.own(&prompt) != 0 {
            if words.is_empty() {
                prompt.call("clear", &[]);
            } else {
                prompt.call("show_prompt", vslice![words, key]);
            }
        } else {
            change(
                &mut prompt,
                &[("words", words.to_variant()), ("key", key.to_variant())],
            );
            prompt.set_visible(!words.is_empty());
        }
    }

    fn time(&mut self, caption: &str, mode: &str) {
        let Ok(mut strip) = self.hud.get("strip").try_to::<Gd<Control>>() else {
            return;
        };
        let running = self.phase != 0 && (self.kind != Kind::Course || self.playable);
        let value = if running {
            clock(self.left)
        } else {
            String::new()
        };
        let low = (self.kind == Kind::Course || running) && self.left <= 10.0;
        if SCORE.own(&strip) & 1 != 0 {
            strip.call("show_clock", vslice![value, low, caption, mode]);
        } else {
            change(
                &mut strip,
                &[
                    ("clock", value.to_variant()),
                    ("clock_low", low.to_variant()),
                    ("target", caption.to_variant()),
                    ("mode_name", mode.to_variant()),
                ],
            );
        }
    }

    fn counts(&mut self) -> (i64, i64) {
        #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
        if self.kind == Kind::Prop {
            return (
                crate::gs_net::prop_hunt::alive(&mut self.game, 1),
                crate::gs_net::prop_hunt::alive(&mut self.game, 2),
            );
        }
        #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
        if self.kind == Kind::Hide {
            return (
                crate::hide_seek_port::net::alive(&mut self.game, 1),
                crate::hide_seek_port::net::alive(&mut self.game, 2),
            );
        }
        #[cfg(all(
            feature = "brain",
            feature = "doors",
            feature = "crowd",
            feature = "net_bits"
        ))]
        if self.kind == Kind::Murder {
            return crate::murder::net::counts(&mut self.game);
        }
        let mut counts = [0, 0];
        let players = self.game.get("players").to::<AnyDictionary>();
        let sides = self.game.get("sides").to::<AnyDictionary>();
        for (id, player) in players.iter_shared() {
            if let Ok(player) = player.try_to::<Obj>()
                && alive(&player)
                && let Some(side) = sides
                    .get(&id)
                    .and_then(|v| v.try_to::<i64>().ok())
                    .filter(|s| *s == 1 || *s == 2)
            {
                counts[side as usize - 1] += 1;
            }
        }
        if self.kind == Kind::Murder {
            counts[0] += counts[1];
        }
        (counts[0], counts[1])
    }

    fn scores(&mut self) {
        let Ok(mut strip) = self.hud.get("strip").try_to::<Gd<Control>>() else {
            return;
        };
        let hooks = SCORE.own(&strip);
        if self.phase == 0 {
            if hooks & 4 != 0 {
                strip.call("hide_scores", &[]);
            } else {
                change(&mut strip, &[("sides", false.to_variant())]);
            }
            return;
        }
        let (left, right) = self.counts();
        let (a, b, first, second) = match self.kind {
            Kind::Prop => (
                "PROPS LEFT",
                "HUNTERS",
                Color::from_rgb(0.30, 0.58, 0.96),
                Color::from_rgb(0.97, 0.56, 0.16),
            ),
            Kind::Hide => (
                "HIDDEN",
                "SEEKERS",
                Color::from_rgb(0.22, 0.52, 1.0),
                Color::from_rgb(0.98, 0.42, 0.12),
            ),
            _ => (
                "ALIVE",
                "MURDERERS",
                Color::from_rgb(0.32, 0.62, 0.36),
                Color::from_rgb(0.78, 0.12, 0.12),
            ),
        };
        if hooks & 2 != 0 {
            strip.call("show_scores", vslice![left, right, a, b, first, second]);
        } else {
            change(
                &mut strip,
                &[
                    ("left_score", left.to_variant()),
                    ("right_score", right.to_variant()),
                    ("left_tag", a.to_variant()),
                    ("right_tag", b.to_variant()),
                    ("left_colour", first.to_variant()),
                    ("right_colour", second.to_variant()),
                    ("sides", true.to_variant()),
                ],
            );
        }
    }

    fn disc(&mut self, colour: Color, letter: &str, title: &str, detail: &str) {
        visible(&self.hud, "_disc", self.live);
        if !self.live {
            label(&self.hud, "_as", "");
            label(&self.hud, "_lock", "");
            return;
        }
        let Ok(mut disc) = self.hud.get("_disc").try_to::<Gd<Control>>() else {
            return;
        };
        let previous = if self.kind == Kind::Hide {
            child(&self.hud, "_disc_style")
                .map(|s| s.get("bg_color"))
                .unwrap_or_default()
        } else {
            self.hud.get("_disc_colour")
        };
        if previous != colour.to_variant() {
            let mut style = StyleBoxFlat::new_gd();
            style.set_bg_color(colour);
            style.set_corner_radius_all(40);
            style.set_border_color(Color::from_rgba(1.0, 1.0, 1.0, 0.85));
            style.set_border_width_all(3);
            disc.add_theme_stylebox_override("panel", &style);
            if self.kind == Kind::Hide {
                self.hud.set("_disc_style", &style.to_variant());
            } else {
                self.hud.set("_disc_colour", &colour.to_variant());
            }
        }
        label(&self.hud, "_disc_label", letter);
        label(&self.hud, "_as", title);
        label(&self.hud, "_lock", detail);
    }

    fn meter(&mut self, prefix: &str, shown: bool, right: f64, text: &str) {
        visible(&self.hud, &format!("_{prefix}_back"), shown);
        visible(&self.hud, &format!("_{prefix}_fill"), shown);
        if shown && let Some(mut fill) = child(&self.hud, &format!("_{prefix}_fill")) {
            fill.set("offset_right", &right.to_variant());
        }
        label(
            &self.hud,
            &format!("_{prefix}_label"),
            if shown { text } else { "" },
        );
    }

    fn vitals(&self, health: Option<Obj>) {
        visible(&self.hud, "vitals", health.is_some());
        let (Some(health), Ok(mut vital)) =
            (health, self.hud.get("vitals").try_to::<Gd<Control>>())
        else {
            return;
        };
        let hp = num(&health, "health");
        let max = num(&health, "max_health").max(0.001);
        static VITALS: Stock = Stock::new("gs_vitals.gd", &["show_vitals"]);
        if VITALS.own(&vital) != 0 {
            vital.call("show_vitals", vslice![hp, max]);
            return;
        }
        if !flag(&vital.clone().upcast(), "_primed") {
            vital.set("_shown", &(hp / max).clamp(0.0, 1.0).to_variant());
            vital.set("_shown_armour", &0.0f64.to_variant());
            vital.set("_primed", &true.to_variant());
        }
        change(
            &mut vital,
            &[
                ("health", hp.to_variant()),
                ("max_health", max.to_variant()),
                ("armour", 0.0f64.to_variant()),
                ("max_armour", 100.0f64.to_variant()),
                ("bonus", 0.0f64.to_variant()),
            ],
        );
    }

    fn rig(&mut self) -> Option<Obj> {
        if self.kind == Kind::Prop && self.hooks & 256 != 0 {
            return self.hud.call("_rig", &[]).try_to().ok();
        }
        let reader = self.hud.get("weapons_fn").to::<Callable>();
        if reader.is_valid() {
            return reader.call(&[]).try_to().ok();
        }
        if self.kind == Kind::Prop {
            self.player.as_ref().and_then(|p| child(p, "weapons"))
        } else {
            None
        }
    }

    fn ammo(&mut self, show: bool) {
        let rig = self.rig().filter(|_| show);
        let armed = rig
            .as_ref()
            .and_then(|r| child(r, "arsenal"))
            .is_some_and(|a| !crate::held_slot::current(&a).is_nil());
        visible(&self.hud, "ammo", armed);
        super::weapon(&self.hud, rig, false);
    }
}

fn alive(player: &Obj) -> bool {
    child(player, "health").is_none_or(|h| flag(&h, "alive"))
}

pub(crate) fn frame(mut hud: Obj, delta: f64) {
    let (kind, hooks) = if PH.extends(&hud) {
        (Kind::Prop, PH.own(&hud))
    } else if HS.extends(&hud) {
        (Kind::Hide, HS.own(&hud))
    } else if MM.extends(&hud) {
        (Kind::Murder, MM.own(&hud))
    } else if WO.extends(&hud) {
        (Kind::Course, WO.own(&hud))
    } else {
        return;
    };
    let player = child(&hud, "player");
    let blind = if hooks & 2 != 0 {
        hud.call("is_blind", &[]).booleanize()
    } else {
        player.as_ref().is_some_and(|p| flag(p, "blinded"))
    };
    let game = child(&hud, "game");
    let phase = game.as_ref().map_or(0, |g| whole(g, "phase"));
    let side = game
        .as_ref()
        .zip(player.as_ref())
        .and_then(|(g, p)| {
            g.get("sides")
                .try_to::<AnyDictionary>()
                .ok()?
                .get(&p.get("player_id"))
        })
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or_default();
    let up = player.as_ref().is_some_and(alive);
    let live = up && side != 0 && player.as_ref().is_some_and(|p| !flag(p, "watching"));
    let folded = matches!(kind, Kind::Prop | Kind::Hide)
        && if hooks & 4 != 0 {
            hud.call("is_blindfolded", &[]).booleanize()
        } else {
            phase == 1 && side == 2 && up
        };
    if hooks & 1 != 0 {
        hud.call("present_blind", &[delta.to_variant()]);
    } else {
        fade(&hud, "blind_overlay", blind, delta);
        if matches!(kind, Kind::Prop | Kind::Hide) {
            fade(&hud, "blindfold", folded, delta);
            visible(&hud, "_blindfold_label", folded);
        }
    }
    if kind == Kind::Course {
        timer(&mut hud, "_ticker_for", "_ticker", delta);
    }
    let Some(game) = game else {
        return;
    };
    let Some(config) = child(&game, "config") else {
        return;
    };
    if child(&hud, "_root").is_none() {
        return;
    }
    let playable = if flag(&game, "authoritative") {
        game.get("players").to::<AnyDictionary>().len() >= 2
    } else {
        flag(&game, "remote_playable")
    };
    let left = if kind == Kind::Course {
        wipeout::remaining(&game, &config, phase)
    } else {
        match phase {
            1 => limit(&game, &config, kind, true) - num(&game, "phase_elapsed"),
            2 => {
                limit(&game, &config, kind, false)
                    - num(
                        &game,
                        if kind == Kind::Murder {
                            "play_elapsed"
                        } else {
                            "seek_elapsed"
                        },
                    )
            }
            _ => 0.0,
        }
    }
    .max(0.0);
    let settings = hud.get("_platform_class").try_to::<Obj>().ok();
    let override_touch = settings.map_or(-1, |s| whole(&s, "touch_override"));
    let os = Os::singleton();
    let touch = if override_touch >= 0 {
        override_touch == 1
    } else {
        os.has_feature("android")
            || os.has_feature("ios")
            || godot::classes::DisplayServer::singleton().is_touchscreen_available()
    };
    let touch = touch
        || kind == Kind::Murder
            && os
                .get_cmdline_user_args()
                .as_slice()
                .iter()
                .any(|v| v.to_string() == "--touch");
    let mut frame = Frame {
        hud,
        game,
        config,
        player,
        kind,
        hooks,
        phase,
        side,
        live,
        folded,
        blind,
        touch,
        playable,
        left,
    };
    if kind == Kind::Course {
        wipeout::present(&mut frame, delta);
    } else {
        let caption = match (kind, phase) {
            (Kind::Prop, 1) => "until hunters are released",
            (Kind::Hide, 1) => "until seekers are released",
            (Kind::Murder, 1) => "until weapons are out",
            (Kind::Murder, 2) => "until bystanders win",
            (Kind::Prop, 2) if whole(&frame.config, "timeout_winner") == 1 => "until props win",
            (Kind::Hide, 2) if whole(&frame.config, "timeout_winner") == 1 => "until hiders win",
            (_, 2) => "time left",
            _ if !playable => "waiting for players",
            _ => "between rounds",
        };
        let mode = frame
            .game
            .get("map_doc")
            .to::<VarDictionary>()
            .get("name")
            .map_or_else(String::new, |v| v.to_string());
        frame.time(caption, &mode);
        frame.scores();
        hunters::present(&mut frame);
    }
    if BASE.own(&frame.hud) & 1 != 0 {
        frame.hud.call("tick_shout", &[delta.to_variant()]);
    } else {
        timer(&mut frame.hud, "_shout_for", "_shout", delta);
    }
}
