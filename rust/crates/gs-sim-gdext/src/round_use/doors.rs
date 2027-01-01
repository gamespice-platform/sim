use super::*;
use crate::door_state::GSSimDoorState;
use crate::net_glue::whole;
use godot::builtin::AnyDictionary;
static SEEK: Stock = Stock::new(
    "hs_game_play.gd",
    &["toy_aimed", "use_toy", "use_door", "_advance_doors"],
);
static MURDER: Stock = Stock::new(
    "mm_game_use.gd",
    &["toy_aimed", "use_toy", "use_door", "_advance_doors"],
);
static HIDER: Stock = Stock::new(
    "hs_player.gd",
    &["eye_position", "aim_direction", "is_alive", "hull_height"],
);
static VICTIM: Stock = Stock::new("mm_player.gd", &["eye_position", "aim_direction"]);
fn state(doors: &Obj) -> Option<Gd<GSSimDoorState>> {
    doors.get("_state").try_to().ok()
}
pub(crate) fn pose(game: &mut Obj, hide: bool) {
    let Some(mut doors) = obj(game, "map").and_then(|m| obj(&m, "doors")) else {
        return;
    };
    let stock = if hide { &SEEK } else { &MURDER };
    if stock.own(game) & 8 != 0 {
        game.call("_advance_doors", &[]);
        return;
    }
    let tick = whole(game, "_tick");
    if door_hooks(&doors) & 4 != 0 || hide && flag(&doors, "_own_posing") {
        doors.call("pose_at", vslice![tick]);
    } else if let Some(mut table) = state(&doors) {
        let bodies = doors.get("_bodies").to();
        let reach = doors.get("_reach").try_to().ok();
        table.bind_mut().pose(tick, bodies, reach);
    }
}
fn eye(player: &mut Obj, hide: bool) -> Option<(Vector3, Vector3)> {
    let hooks = if hide {
        HIDER.own(player)
    } else {
        VICTIM.own(player)
    };
    let state = obj(&obj(player, "controller")?, "state")?;
    let mut eye = crate::fps_state::get(&state, "position").to::<Vector3>();
    eye.y += (1.6 - 0.8 * crate::fps_state::value::<f64>(&state, "crouch_fraction")) as f32;
    if hooks & 1 != 0 {
        eye = player.call("eye_position", &[]).to();
    }
    let pitch = num(&state, "pitch").to_radians() as f32;
    let yaw = crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32;
    let mut aim = Vector3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    if hooks & 2 != 0 {
        aim = player.call("aim_direction", &[]).to();
    }
    Some((eye, aim))
}
fn blocked(
    players: &AnyDictionary,
    table: &GSSimDoorState,
    index: i64,
    from: f64,
    to: f64,
    flip: bool,
    hide: bool,
) -> bool {
    for (_, v) in players.iter_shared() {
        let Ok(mut player) = v.try_to::<Obj>() else {
            continue;
        };
        if flag(&player, "watching") {
            continue;
        }
        let hooks = if hide { HIDER.own(&player) } else { 0 };
        let alive = if hooks & 4 != 0 {
            player.call("is_alive", &[]).booleanize()
        } else {
            obj(&player, "health").is_none_or(|h| flag(&h, "alive"))
        };
        if !alive {
            continue;
        }
        let Some(controller) = obj(&player, "controller") else {
            continue;
        };
        let Some(state) = obj(&controller, "state") else {
            continue;
        };
        let height = if hooks & 8 != 0 {
            player.call("hull_height", &[]).to::<f64>()
        } else {
            obj(&controller, "tunables").map_or(1.8, |t| num(&t, "stand_height"))
        };
        if table.sweeps(
            index,
            crate::fps_state::get(&state, "position").to(),
            0.35,
            height,
            from,
            to,
            i64::from(flip),
        ) {
            return true;
        }
    }
    false
}
fn open(
    game: &mut Obj,
    doors: &mut Obj,
    index: i64,
    id: &Variant,
    eye: Vector3,
    hide: bool,
) -> bool {
    if !obj(game, "config").is_some_and(|c| flag(&c, "doors_enabled")) {
        return false;
    }
    let Some(mut table) = state(doors) else {
        return false;
    };
    let hooks = door_hooks(doors);
    let tick = whole(game, "_tick");
    let Some(mut row) = doors
        .get("doors")
        .to::<Array<VarDictionary>>()
        .get(index as usize)
    else {
        return false;
    };
    let moving = if hooks & 32 != 0 {
        doors.call("moving", vslice![index, tick]).booleanize()
    } else {
        table.bind().moving(index, tick)
    };
    if moving {
        return false;
    }
    let from = if hooks & 64 != 0 {
        doors.call("fraction", vslice![index, tick]).to::<f64>()
    } else {
        table.bind().fraction(index, tick)
    };
    let open = !is_open(doors, index, &row);
    let to = if open { 1. } else { 0. };
    let flip = if open && eye != Vector3::INF {
        if hooks & 128 != 0 {
            doors.call("flips_for", vslice![index, eye]).booleanize()
        } else {
            table.bind().flips_for(index, eye)
        }
    } else if hooks & 256 != 0 {
        doors.call("is_flipped", vslice![index]).booleanize()
    } else {
        row.get_or_nil("flip").booleanize()
    };
    let players = game.get("players").to::<AnyDictionary>();
    if blocked(&players, &table.bind(), index, from, to, flip, hide) {
        if players
            .get(id)
            .and_then(|v| v.try_to::<Obj>().ok())
            .is_some_and(|p| !flag(&p, "is_bot"))
        {
            let name = row.at("spec").to::<VarDictionary>().at("name").stringify();
            let name = if name.is_empty() {
                format!("door {index}")
            } else {
                name.to_string()
            };
            game.emit_signal(
                "refused",
                vslice![*id, format!("Somebody is in the way of the {name}.")],
            );
        }
        return false;
    }
    if hooks & 8 != 0 {
        doors.call("apply", vslice![index, open, flip, tick]);
    } else {
        row.set("open", open);
        row.set("flip", flip);
        row.set("since", tick);
        if hooks & 16 != 0 {
            doors.call("_state_sync", vslice![index]);
        } else {
            table
                .bind_mut()
                .set_state(index, open, flip, tick, row.at("ticks").to());
        }
    }
    game.emit_signal("door_used", vslice![index, open, flip, tick, *id]);
    if players.contains_key(id)
        && let Some(mut progress) = obj(game, "progress")
    {
        progress.call("on_door", vslice![*id]);
    }
    true
}
pub(crate) fn uses(game: &mut Obj, pressed: VarArray, hide: bool) {
    let Some(map) = obj(game, "map") else {
        return;
    };
    let players = game.get("players").to::<AnyDictionary>();
    let hooks = if hide {
        SEEK.own(game)
    } else {
        MURDER.own(game)
    };
    for id in pressed.iter_shared() {
        let Some(mut player) = players.get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let Some((eye, aim)) = eye(&mut player, hide) else {
            continue;
        };
        let mut toys = obj(&map, "toys");
        let index = if hooks & 1 != 0 {
            game.call("toy_aimed", vslice![player]).to::<i64>()
        } else if let Some(toys) = &mut toys {
            let reach = if hide {
                2.3
            } else {
                obj(game, "config").map_or(0., |c| num(&c, "toy_reach"))
            };
            toy_aim(toys, eye, aim, reach)
        } else {
            -1
        };
        if index >= 0 {
            if hooks & 2 != 0 {
                game.call("use_toy", vslice![index, id]);
            } else if let Some(toys) = &mut toys {
                super::play(toys, index, eye, aim);
            }
            continue;
        }
        let Some(mut doors) = obj(&map, "doors") else {
            continue;
        };
        let index = door_index(&mut doors, eye, aim);
        if index < 0 {
            continue;
        }
        if hooks & 4 != 0 {
            game.call("use_door", vslice![index, id]);
        } else {
            open(game, &mut doors, index, &id, eye, hide);
        }
    }
}

pub(crate) fn aimed(game: &Obj, player: Option<Obj>, hide: bool) -> i64 {
    let Some(mut player) = player else {
        return -1;
    };
    let Some(mut toys) = obj(game, "map").and_then(|m| obj(&m, "toys")) else {
        return -1;
    };
    let Some((eye, aim)) = eye(&mut player, hide) else {
        return -1;
    };
    let reach = if hide {
        2.3
    } else {
        obj(game, "config").map_or(0., |c| num(&c, "toy_reach"))
    };
    toy_aim(&mut toys, eye, aim, reach)
}
fn player(game: &Obj, by: &StringName) -> Option<Obj> {
    game.get("players")
        .to::<AnyDictionary>()
        .get(by)?
        .try_to()
        .ok()
}
pub(crate) fn use_toy(game: &Obj, index: i64, by: StringName, hide: bool) -> bool {
    let Some(mut player) = player(game, &by) else {
        return false;
    };
    let Some(mut toys) = obj(game, "map").and_then(|m| obj(&m, "toys")) else {
        return false;
    };
    let Some((eye, aim)) = eye(&mut player, hide) else {
        return false;
    };
    play(&mut toys, index, eye, aim)
}
pub(crate) fn use_door(game: &mut Obj, index: i64, by: StringName, hide: bool) -> bool {
    let Some(mut doors) = obj(game, "map").and_then(|m| obj(&m, "doors")) else {
        return false;
    };
    let at = player(game, &by)
        .and_then(|mut p| eye(&mut p, hide))
        .map_or(Vector3::INF, |v| v.0);
    open(game, &mut doors, index, &by.to_variant(), at, hide)
}
