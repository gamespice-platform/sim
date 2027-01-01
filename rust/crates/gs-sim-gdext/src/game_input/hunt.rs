use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Game {
    Prop,
    Hide,
    Murder,
}

static PH: Stock = Stock::new(
    "ph_client.gd",
    &[
        "_covered",
        "_pointer_ours",
        "_key_pressed",
        "is_spectating",
        "is_roaming",
        "is_hunter",
        "_roam_mouse",
        "_wheel_pressed",
    ],
);
static HS: Stock = Stock::new("hs_client.gd", &["_key_pressed", "is_seeker"]);
static HS_BASE: Stock = Stock::new(
    "hs_client_build.gd",
    &["_pointer_ours", "_touch_sampler", "is_seeker"],
);
static MM: Stock = Stock::new("mm_client.gd", &["_key_pressed"]);
static MM_BASE: Stock = Stock::new("mm_client_frame.gd", &["_pointer_ours"]);

fn key(host: &mut Obj, event: &Event, game: Game, watch: bool, live: bool, hunter: bool) -> bool {
    let (roam, view, flash) = match game {
        Game::Prop => ("ph_roam", "ph_view", "ph_flashlight"),
        Game::Hide => ("hs_roam", "hs_view", "hs_flashlight"),
        Game::Murder => ("mm_roam", "mm_view", "mm_flashlight"),
    };
    if action(event, roam) && (watch || game == Game::Prop) {
        host.call("toggle_roam", &[]);
        return true;
    }
    if action(event, view) {
        if watch {
            host.call("spectate_step", &[0i64.to_variant()]);
        } else {
            host.call("toggle_view", &[]);
        }
        return true;
    }
    if !live || watch {
        return false;
    }
    if action(event, flash) {
        if let Some(mut light) = obj(host, "flash") {
            crate::flashlight::nodes::toggle(&mut light);
        }
        return true;
    }
    if game == Game::Murder {
        return false;
    }
    if game == Game::Prop && hunter {
        if action(event, "ph_drop_weapon") {
            host.call("ask_drop_weapon", &[]);
            return true;
        }
        for (id, field) in [
            ("ph_reload", "_reloading"),
            ("ph_aim", "_aiming"),
            ("ph_bash", "_alt"),
        ] {
            if action(event, id) {
                host.set(field, &true.to_variant());
                return true;
            }
        }
        for (i, id) in [
            "ph_slot_1",
            "ph_slot_2",
            "ph_slot_3",
            "ph_slot_4",
            "ph_slot_5",
        ]
        .iter()
        .enumerate()
        {
            if action(event, id) {
                host.set("_slot", &(i as i64 + 1).to_variant());
                return true;
            }
        }
        return false;
    }
    if hunter {
        return false;
    }
    let (taunt, menu) = if game == Game::Prop {
        ("ph_taunt", "ph_taunt_menu")
    } else {
        ("hs_taunt", "hs_taunt_menu")
    };
    if action(event, taunt) {
        host.call("ask_taunt", &[]);
        return true;
    }
    if action(event, menu) {
        host.call("open_taunts", &[]);
        return true;
    }
    if game == Game::Prop {
        if action(event, "ph_disguise") {
            host.call("ask_disguise", &[]);
            return true;
        }
        if action(event, "ph_reveal") {
            host.call("ask_reveal", &[]);
            return true;
        }
        for (turn, id) in [
            "ph_lock",
            "ph_tilt_forward",
            "ph_tilt_back",
            "ph_tilt_left",
            "ph_tilt_right",
            "ph_straighten",
        ]
        .iter()
        .enumerate()
        {
            if action(event, id) {
                host.call("ask_turn", &[(turn as i64).to_variant()]);
                return true;
            }
        }
    }
    false
}

fn handled(host: &Obj) {
    if let Ok(node) = host.clone().try_cast::<Node>()
        && let Some(mut view) = node.get_viewport()
    {
        view.set_input_as_handled();
    }
}

/// Whether a class of its own answers `is_seeker`: the game's stock client is answered here, from `sides`.
fn own_seeker(host: &Obj) -> bool {
    if HS.extends(host) {
        HS.own(host) & 2 != 0
    } else {
        HS_BASE.own(host) & 4 != 0
    }
}

pub(crate) fn input(mut host: Obj, event: Event, game: Game) {
    let prop = game == Game::Prop;
    let hide = game == Game::Hide;
    let hooks = if prop { PH.own(&host) } else { 0 };
    let blocked = if hooks & 1 != 0 {
        host.call("_covered", &[]).booleanize()
    } else {
        covered(&host)
    };
    if blocked {
        return;
    }
    if event.is_action_pressed("ui_cancel") {
        if prop {
            host.set("_aiming", &false.to_variant());
        }
        settings(&host);
        return;
    }
    let touch = obj(&host, "touch").is_some();
    let taken = touch && takes(&host, "touch", &event);
    if hide && touch && (taken || finger(&event)) {
        if !taken && finger(&event) {
            let sampler = if HS_BASE.own(&host) & 2 != 0 {
                host.call("_touch_sampler", &[]).try_to().ok()
            } else {
                sampler(&host)
            };
            if let Some(input) = sampler {
                sample(&host, input, event);
            }
        }
        return;
    }
    let player = obj(&host, "player");
    let live = player
        .as_ref()
        .is_some_and(|p| obj(p, "health").is_none_or(|hp| flag(&hp, "alive")));
    let mode = mode(&host);
    let watch = if hooks & 8 != 0 {
        host.call("is_spectating", &[]).booleanize()
    } else {
        mode != 0
    };
    let roaming = if hooks & 16 != 0 {
        host.call("is_roaming", &[]).booleanize()
    } else {
        mode == 6
    };
    let hunter = if prop && hooks & 32 != 0 {
        host.call("is_hunter", &[]).booleanize()
    } else if hide && own_seeker(&host) {
        host.call("is_seeker", &[]).booleanize()
    } else {
        player.as_ref().is_some_and(|p| {
            obj(&host, "game")
                .and_then(|g| {
                    g.get("sides")
                        .try_to::<godot::builtin::AnyDictionary>()
                        .ok()
                })
                .and_then(|sides| sides.get(&p.get("player_id")))
                .is_some_and(|v| v.try_to::<i64>().ok() == Some(2))
        })
    };
    let pointer_override = match game {
        Game::Prop => hooks & 2 != 0,
        Game::Hide => HS_BASE.own(&host) & 1 != 0,
        Game::Murder => MM_BASE.own(&host) != 0,
    };
    let pointer = if pointer_override {
        host.call("_pointer_ours", &[]).booleanize()
    } else {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    };
    if (event.is_class("InputEventKey") || hide && event.is_class("InputEventAction"))
        && event.is_pressed()
        && !event.is_echo()
    {
        let custom = match game {
            Game::Prop => hooks & 4 != 0,
            Game::Hide => HS.own(&host) & 1 != 0,
            Game::Murder => MM.own(&host) != 0,
        };
        let taken = if custom {
            host.call("_key_pressed", &[event.to_variant()])
                .booleanize()
        } else {
            key(&mut host, &event, game, watch, live, hunter)
        };
        if taken {
            handled(&host);
            return;
        }
    }
    if prop {
        for (id, field) in [
            ("ph_reload", "_reloading"),
            ("ph_aim", "_aiming"),
            ("ph_bash", "_alt"),
        ] {
            if event.is_action_released(id) {
                host.set(field, &false.to_variant());
            }
        }
        let step = step(&event);
        let changed = if hooks & 128 != 0 {
            host.call("_wheel_pressed", &[event.to_variant()])
                .booleanize()
        } else if pointer && live && !watch && hunter && step != 0 {
            wheel(&mut host, step, true);
            true
        } else {
            false
        };
        if changed {
            handled(&host);
            return;
        }
    } else if watch && ask(&event) == Some(0) {
        host.call("spectate_step", &[1i64.to_variant()]);
        return;
    }
    if game == Game::Murder && touch && finger(&event) {
        if !taken && let Some(input) = sampler(&host) {
            sample(&host, input, event);
        }
        return;
    }
    if prop && (taken || finger(&event)) {
        return;
    }
    if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>() {
        let index = button.get_button_index();
        if watch {
            if prop {
                host.set("_firing", &false.to_variant());
                host.set("_alt", &false.to_variant());
            }
            if button.is_pressed()
                && (index == MouseButton::RIGHT || prop && index == MouseButton::LEFT)
            {
                let step = if index == MouseButton::RIGHT {
                    -1i64
                } else {
                    1
                };
                host.call("spectate_step", &[step.to_variant()]);
            }
            return;
        }
        if prop {
            let held = button.is_pressed() && hunter;
            if index == MouseButton::LEFT {
                host.set("_firing", &held.to_variant());
            } else if button.is_action("ph_aim") {
                host.set("_aiming", &held.to_variant());
            } else if button.is_action("ph_bash") {
                host.set("_alt", &held.to_variant());
            }
        }
    }
    if !pointer || player.is_none() {
        return;
    }
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        if roaming {
            if prop && hooks & 64 != 0 {
                host.call("_roam_mouse", &[motion.to_variant()]);
                return;
            }
            let mut relative = motion.get_relative();
            if prop {
                let tune = obj(&host, "_sampler")
                    .or_else(|| sampler(&host))
                    .and_then(|s| obj(&s, "tunables"));
                let degrees = tune.as_ref().map_or(0.12, |t| num(t, "mouse_sensitivity"));
                let invert = if tune.is_some_and(|t| flag(&t, "invert_look_y")) {
                    -1.0
                } else {
                    1.0
                };
                relative =
                    Vector2::new(-relative.x, -relative.y * invert) * degrees.to_radians() as f32;
            }
            let look = host.get("_roam_look").to::<Vector2>() + relative;
            host.set("_roam_look", &look.to_variant());
            return;
        }
    } else if game == Game::Murder {
        return;
    }
    if let Some(input) = sampler(&host) {
        sample(&host, input, event);
    }
}
