use super::*;

fn fold(f: &mut Frame) {
    if !f.folded || f.hooks & 1 != 0 || f.kind == Kind::Murder {
        return;
    }
    let offered = f.kind == Kind::Prop && flag(&f.hud, "loadout_offered") && !f.touch;
    let mut text = if f.kind == Kind::Prop {
        "Blindfolded while the props hide"
    } else {
        "Counting while they hide"
    }
    .to_owned();
    text.push('\n');
    text.push_str(&clock(f.left));
    if offered {
        text.push_str(&format!(
            "\n{}  Choose your loadout",
            f.key("gs_menu_loadout")
        ));
    }
    label(&f.hud, "_blindfold_label", &text);
}

#[cfg(all(feature = "brain", feature = "doors", feature = "crowd"))]
fn weapon_name(game: &mut Obj) -> String {
    crate::murder::attack::weapon_name(game).to_string()
}
#[cfg(not(all(feature = "brain", feature = "doors", feature = "crowd")))]
fn weapon_name(game: &mut Obj) -> String {
    game.call("weapon_name", &[]).to_string()
}

fn taunt(f: &mut Frame, player: Option<&Obj>) {
    if f.hooks & (if f.kind == Kind::Prop { 128 } else { 64 }) != 0 {
        f.hud.call("_draw_meter", &[f.side.to_variant()]);
        return;
    }
    let value = player.map_or(0.0, |p| num(p, "taunt_meter"));
    let shown = f.side == 1
        && player.is_some_and(alive)
        && f.phase == 2
        && flag(&f.config, "show_taunt_meter")
        && value > 0.02;
    let start = if f.kind == Kind::Prop { 24.0 } else { 112.0 };
    let left = ((1.0 - value) * num(&f.config, "auto_taunt_seconds")).ceil() as i64;
    f.meter(
        "meter",
        shown,
        start + 200.0 * value.clamp(0.0, 1.0),
        &format!("Move, or you taunt in {left} s"),
    );
}

fn prop(f: &mut Frame, player: Option<&Obj>) {
    let disguise = player.and_then(|p| child(p, "disguise"));
    let id = disguise
        .as_ref()
        .map(|d| d.get("prop_id").stringify())
        .unwrap_or_default();
    let disguised = !id.is_empty();
    let locked = disguised && disguise.as_ref().is_some_and(|d| flag(d, "locked"));
    let aside = !disguised && player.is_some_and(|p| !p.get("set_aside").is_nil());
    if f.hooks & 16 != 0 {
        f.hud.call("_draw_vitals", &[f.side.to_variant()]);
    } else {
        let health = player.filter(|_| f.live).and_then(|p| child(p, "health"));
        f.vitals(health.clone());
        if health.is_none() {
            if whole(&f.hud, "_vitals_state") != -1 {
                f.hud.set("_vitals_state", &(-1i64).to_variant());
                label(&f.hud, "_as", "");
                label(&f.hud, "_lock", "");
                f.prompt("", "");
            }
        } else {
            let colour = if f.side == 1 {
                Color::from_rgb(0.30, 0.58, 0.96)
            } else {
                Color::from_rgb(0.97, 0.56, 0.16)
            };
            if let Some(mut vitals) = child(&f.hud, "vitals") {
                vitals.set("fill_colour", &colour.to_variant());
                vitals.set("show_cross", &(f.side == 2 || !disguised).to_variant());
            }
            let state = f.side
                | (i64::from(disguised) << 4)
                | (i64::from(locked) << 5)
                | (i64::from(aside) << 6)
                | (i64::from(f.blind) << 7);
            if whole(&f.hud, "_vitals_state") != state
                || f.hud.get("_vitals_prop").stringify() != id
            {
                f.hud.set("_vitals_state", &state.to_variant());
                f.hud
                    .set("_vitals_prop", &StringName::from(&id).to_variant());
                if let Ok(mut title) = f.hud.get("_as").try_to::<Gd<Control>>() {
                    title.add_theme_color_override("font_color", colour.lightened(0.45));
                }
                let (title, detail) = if f.side != 1 {
                    ("HUNTER".to_owned(), String::new())
                } else if disguised {
                    let name = child(&f.game, "props_catalogue").map_or_else(
                        || id.to_string(),
                        |mut cat| {
                            cat.call("title_of", &[StringName::from(&id).to_variant()])
                                .to_string()
                        },
                    );
                    let detail = if locked {
                        "ROTATION LOCKED".to_owned()
                    } else {
                        format!("rotation free  ({} locks)", f.key("ph_lock"))
                    };
                    (format!("You are: {name}"), detail)
                } else if aside {
                    (
                        "Showing yourself  (+points)".to_owned(),
                        format!("{} to hide again", f.key("ph_reveal")),
                    )
                } else {
                    ("PROP".to_owned(), String::new())
                };
                label(&f.hud, "_as", &title);
                label(&f.hud, "_lock", &detail);
                if f.side == 1 && !aside && !disguised && !f.blind {
                    let key = f.key("ph_disguise");
                    f.prompt("Look at a prop and become it", &key);
                } else {
                    f.prompt("", "");
                }
            }
        }
    }
    if f.hooks & 32 != 0 {
        f.hud.call("_draw_ammo", &[f.side.to_variant()]);
    } else {
        f.ammo(f.live && f.side == 2 && !f.folded);
    }
    taunt(f, player);
    visible(
        &f.hud,
        "_crosshair",
        f.side == 2 && player.is_some_and(alive) && !f.folded,
    );
    if f.hooks & 64 != 0 {
        f.hud.call("_draw_hints", &[f.side.to_variant()]);
        return;
    }
    let mut lines = Vec::new();
    if f.live && !f.folded {
        if f.side == 1 && !f.touch {
            lines.push(format!("{}  Become what you look at", f.key("ph_disguise")));
            lines.push(format!(
                "{}  Show yourself / hide again",
                f.key("ph_reveal")
            ));
            lines.push(format!("{}  Lock rotation", f.key("ph_lock")));
            lines.push(format!(
                "{} / {}  Taunt / pick one",
                f.key("ph_taunt"),
                f.key("ph_taunt_menu")
            ));
            lines.push(format!(
                "{} {} {} {}  Tilt   {}  Upright",
                f.key("ph_tilt_forward"),
                f.key("ph_tilt_back"),
                f.key("ph_tilt_left"),
                f.key("ph_tilt_right"),
                f.key("ph_straighten")
            ));
        } else if f.side == 2 {
            lines.push("Shoot the props. Shooting furniture hurts you.".to_owned());
            lines.push(weapon_hint(f));
            lines.push(format!(
                "{}  Aim   {}  Quick melee",
                f.key("ph_aim"),
                f.key("ph_bash")
            ));
            if flag(&f.hud, "loadout_offered") && !f.touch {
                lines.push(format!(
                    "{}  Loadout (next round)",
                    f.key("gs_menu_loadout")
                ));
            }
        }
        let wait = player.map_or(0.0, |p| num(p, "reveal_wait"));
        if f.side == 1 && wait > 0.0 && disguised {
            lines.push(format!("show yourself again in {} s", wait.ceil() as i64));
        }
    }
    label(&f.hud, "_hints", &lines.join("\n"));
}

fn weapon_hint(f: &mut Frame) -> String {
    if f.hooks & 512 != 0 {
        return f.hud.call("_weapon_hint", &[]).to_string();
    }
    let slots = f
        .rig()
        .and_then(|r| child(&r, "arsenal"))
        .map_or_else(|| vec![1, 2, 3], |a| crate::held_slot::slots(&a));
    let mut weapons = Vec::new();
    let mut grenade = String::new();
    for i in slots {
        if !(1..=5).contains(&i) {
            continue;
        }
        let text = f.key(&format!("ph_slot_{i}"));
        if i == 5 {
            grenade = text;
        } else {
            weapons.push(text);
        }
    }
    let mut line = format!("{}  Reload", f.key("ph_reload"));
    if !weapons.is_empty() {
        line.push_str(&format!("   {}  Weapons", weapons.join(" ")));
    }
    if !grenade.is_empty() {
        line.push_str(&format!("   {grenade}  Grenade"));
    }
    line
}

fn hide(f: &mut Frame, player: Option<&Obj>) {
    let mode = whole(&f.config, "catch_mode");
    let sight = mode != 0;
    if f.hooks & 16 != 0 {
        f.hud.call("_draw_disc", &[f.side.to_variant()]);
    } else if f.side == 2 {
        let detail = if player.is_some_and(|p| num(p, "held_until") >= 0.0) && f.phase == 2 {
            "caught — you can move in a moment"
        } else if mode == 2 {
            "touch them, or keep them in sight"
        } else if sight {
            "keep them in sight to catch them"
        } else {
            "touch them to catch them"
        };
        f.disc(Color::from_rgb(0.98, 0.42, 0.12), "S", "SEEKER", detail);
    } else {
        f.disc(Color::from_rgb(0.22, 0.52, 1.0), "H", "HIDER", "");
    }
    if f.hooks & 32 != 0 {
        f.hud.call("_draw_hints", &[f.side.to_variant()]);
    } else {
        let text = if f.live && !f.touch && !f.folded {
            let moving = format!(
                "Shift  Sprint    Ctrl  Crouch    {}  Doors",
                f.key("hs_use")
            );
            if f.side == 1 {
                format!(
                    "Hide. Don't get caught.\n{moving}\n{} / {}  Taunt / pick one",
                    f.key("hs_taunt"),
                    f.key("hs_taunt_menu")
                )
            } else {
                format!(
                    "Find the hiders and {} them.\n{moving}",
                    if mode == 1 { "watch" } else { "tag" }
                )
            }
        } else {
            String::new()
        };
        label(&f.hud, "_hints", &text);
    }
    taunt(f, player);
    if f.hooks & 128 != 0 {
        f.hud.call("_draw_seen", &[f.side.to_variant()]);
    } else {
        let seen = player.map_or(0.0, |p| num(p, "sight_meter"));
        f.meter(
            "seen",
            f.side == 1 && player.is_some_and(alive) && f.phase == 2 && sight && seen > 0.01,
            -120.0 + 240.0 * seen.clamp(0.0, 1.0),
            "YOU'RE BEING WATCHED",
        );
    }
    if let Some(mut cross) = child(&f.hud, "_crosshair") {
        cross.set("suppressed", &f.folded.to_variant());
    }
}

fn murder(f: &mut Frame, player: Option<&Obj>) {
    let role = if f.hooks & 4 != 0 {
        f.hud.call("role_of", &[]).to_string()
    } else if f.phase == 0 || player.is_none() {
        String::new()
    } else if f.side == 2 {
        "murderer".to_owned()
    } else if f.side == 1 && player.is_some_and(|p| flag(p, "has_gun")) {
        "gunner".to_owned()
    } else if f.side == 1 {
        "bystander".to_owned()
    } else {
        String::new()
    };
    f.live &= !role.is_empty();
    let role_id = StringName::from(role.as_str());
    let drawn = player.is_some_and(|p| flag(p, "weapon_drawn"));
    let killer = role == "murderer";
    let gun = role == "gunner";
    let name = if killer {
        weapon_name(&mut f.game)
    } else {
        "Gun".to_owned()
    };
    if f.hooks & 16 != 0 {
        f.hud.call("_draw_disc", &[role_id.to_variant()]);
    } else if killer {
        let mut detail = if f.phase == 1 {
            format!("your {} comes out when the grace ends", name.to_lowercase())
        } else if drawn {
            format!("{name} DRAWN — anybody who sees it knows")
        } else {
            format!("{name} put away")
        };
        let blood = player.map_or(0, |p| whole(p, "blood"));
        if blood > 0 {
            detail.push_str(&format!("   ·   blood shows ({blood})"));
        }
        f.disc(Color::from_rgb(0.78, 0.12, 0.12), "M", "MURDERER", &detail);
    } else if gun {
        f.disc(
            Color::from_rgb(0.20, 0.45, 0.90),
            "G",
            "BYSTANDER — YOU HAVE THE GUN",
            if flag(&f.config, "drop_on_miss") {
                "one shot: a miss drops it"
            } else {
                "shoot the murderer"
            },
        );
    } else {
        f.disc(
            Color::from_rgb(0.32, 0.62, 0.36),
            "B",
            "BYSTANDER",
            if player.is_some_and(|p| flag(p, "gun_banned")) {
                "you may not pick up the gun again"
            } else {
                "stay alive; a dropped gun is anybody's"
            },
        );
    }
    if f.hooks & 128 != 0 {
        f.hud.call("_draw_weapon_icon", &[role_id.to_variant()]);
    } else if let Ok(mut icon) = f.hud.get("weapon_icon").try_to::<Gd<Control>>() {
        let id = if f.live && gun {
            StringName::from("gun")
        } else if f.live && killer {
            f.game.call("weapon_id", &[]).to()
        } else {
            StringName::default()
        };
        if icon.get("weapon_id") != id.to_variant() {
            let texture = if id.is_empty() {
                Variant::nil()
            } else {
                child(&f.hud, "_icons").map_or_else(Variant::nil, |mut style| {
                    style.call("texture", &[id.to_variant()])
                })
            };
            change(
                &mut icon,
                &[("texture", texture), ("weapon_id", id.to_variant())],
            );
        }
        let mut tint = icon.get_modulate();
        tint.a = if killer && !drawn { 0.45 } else { 1.0 };
        icon.set_modulate(tint);
    }
    if f.hooks & 32 != 0 {
        f.hud.call("_draw_hints", &[role_id.to_variant()]);
    } else {
        let text = if f.live && !f.touch {
            let moving = format!(
                "Shift  Sprint    Ctrl  Crouch    {}  Doors",
                f.key("mm_use")
            );
            if killer {
                format!(
                    "Kill everybody. Don't get seen.\n{moving}\n{}  Draw / put away    {}  Stab",
                    f.key("mm_holster"),
                    f.key("mm_attack")
                )
            } else if gun {
                format!(
                    "Find the murderer. Shoot only when sure.\n{moving}\n{}  Shoot",
                    f.key("mm_attack")
                )
            } else {
                format!("Stay alive. Watch who has a weapon out.\n{moving}")
            }
        } else {
            String::new()
        };
        label(&f.hud, "_hints", &text);
    }
    if f.hooks & 64 != 0 {
        f.hud.call("_draw_meter", &[role_id.to_variant()]);
    } else {
        let span = if gun {
            num(&f.config, "gun_cooldown")
        } else if killer && drawn {
            f.game.call("melee_cooldown", &[]).to()
        } else {
            0.0
        };
        let ready = player.map_or(0.0, |p| num(p, "ready_in"));
        let shown = span > 0.0 && player.is_some_and(alive) && ready > 0.05;
        let amount = if shown {
            1.0 - (ready / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        f.meter(
            "meter",
            shown,
            112.0 + 200.0 * amount,
            &format!("{name} ready in {ready:.1} s"),
        );
    }
    if let Some(mut cross) = child(&f.hud, "_crosshair") {
        cross.set(
            "suppressed",
            &player.is_some_and(|p| flag(p, "watching")).to_variant(),
        );
    }
}

fn door(f: &mut Frame, player: &Obj) -> String {
    if !alive(player) || flag(player, "watching") || f.folded {
        return String::new();
    }
    let Some(map) = child(&f.game, "map") else {
        return String::new();
    };
    let Some(mut controller) = child(player, "controller") else {
        return String::new();
    };
    let held = StringName::from(if f.kind == Kind::Hide {
        "hs_hold"
    } else {
        "mm_hold"
    });
    let Some(state) = child(&controller, "state") else {
        return String::new();
    };
    if crate::movement_modifiers::has(&mut controller, &held) {
        return String::new();
    }
    let mut eye = state.get("position").to::<Vector3>();
    eye.y += (1.6 - 0.8 * crate::fps_state::value::<f64>(&state, "crouch_fraction")) as f32;
    let pitch = num(&state, "pitch").to_radians() as f32;
    let yaw = crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32;
    let aim = Vector3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    if let Some(mut toys) = child(&map, "toys") {
        let reach = if f.kind == Kind::Hide {
            2.3
        } else {
            num(&f.config, "toy_reach")
        };
        let index = crate::round_use::toy_aim(&mut toys, eye, aim, reach);
        if index >= 0 {
            return crate::round_use::prompt(&mut toys, index);
        }
    }
    let Some(mut doors) = child(&map, "doors").filter(|_| flag(&f.config, "doors_enabled")) else {
        return String::new();
    };
    let index = crate::round_use::door_index(&mut doors, eye, aim);
    if index < 0 {
        return String::new();
    }
    let data = doors
        .get("doors")
        .to::<Array<VarDictionary>>()
        .at(index as usize);
    let name = data.at("spec").to::<VarDictionary>().at("name").to_string();
    let verb = if crate::round_use::is_open(&mut doors, index, &data) {
        "Shut"
    } else {
        "Open"
    };
    if name.is_empty() {
        verb.to_owned()
    } else {
        format!("{verb} the {name}")
    }
}

pub(super) fn present(f: &mut Frame) {
    fold(f);
    let player = f.player.clone();
    match f.kind {
        Kind::Prop => {
            prop(f, player.as_ref());
            return;
        }
        Kind::Hide => hide(f, player.as_ref()),
        Kind::Murder => murder(f, player.as_ref()),
        Kind::Course => return,
    }
    if f.hooks & 256 != 0 {
        f.hud.call("_draw_door_prompt", &[]);
        return;
    }
    let words = if f.hooks & 512 != 0 {
        f.hud.call("_door_words", &[]).to_string()
    } else {
        player.as_ref().map_or_else(String::new, |p| door(f, p))
    };
    let key = if words.is_empty() {
        String::new()
    } else {
        f.key(if f.kind == Kind::Hide {
            "hs_use"
        } else {
            "mm_use"
        })
    };
    f.prompt(&words, &key);
}
