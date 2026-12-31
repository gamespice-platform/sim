//! Smash Copter's reliable clock, effects and player requests.
use crate::{game_frame::obj, gs_net::game_io as io, stock::Stock};
use godot::prelude::*;
use gs_sim_snapshot::Reader;
type Obj = Gd<Object>;

fn point(r: &mut Reader) -> Vector3 {
    let [x, y, z] = r.read_vec3_range(-256., 256., 24);
    Vector3::new(x, y, z)
}

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new(
        "sc_net_bridge.gd",
        &[
            "_on_event",
            "_on_request",
            "_apply_clock",
            "_apply_effect",
            "_apply_seat",
            "_apply_round",
            "_apply_death",
            "_apply_armed",
        ],
    );
    let Some((mut bridge, request, peer, kind, body)) = io::action(handler, message, &BRIDGE, "sc")
    else {
        return false;
    };
    if obj(&bridge, "net").is_none_or(|net| net.get("is_server").booleanize() != request) {
        return true;
    }
    let mut r = Reader::new(body.as_slice());
    let game = obj(&bridge, "game");
    let own = BRIDGE.own(&bridge);
    if request {
        match kind {
            0 => {
                bridge.call("_admit", vslice![peer]);
            }
            1 => io::say(&mut bridge, peer, &mut r),
            2 => {
                bridge.call("_board", vslice![peer]);
            }
            3 => {
                let team = r.read_varint();
                if !r.exhausted {
                    bridge.call("_switch_team", vslice![peer, team]);
                }
            }
            4 => {
                let direction = r.read_bits(2).min(2) - 1;
                if !r.exhausted {
                    bridge.call("_spectate_step", vslice![peer, direction]);
                }
            }
            5 => {
                bridge.call("_spectate_roam", vslice![peer]);
            }
            6 if let Some(mut game) = game => {
                let session = io::session(&bridge, peer);
                let key = StringName::from(format!("u{session}").as_str());
                let alive = game
                    .get("players")
                    .to::<godot::builtin::AnyDictionary>()
                    .get(&key)
                    .and_then(|v| v.try_to::<Obj>().ok())
                    .is_some_and(|player| super::super::world::alive(&player));
                static GAME: Stock = Stock::new(
                    "sc_game.gd",
                    &[
                        "toggle_flashlight",
                        "flashlight_conf",
                        "_flashlight_layout_id",
                    ],
                );
                if GAME.own(&game) != 0 || obj(&game, "flashlight_config").is_none() {
                    if session != 0 {
                        game.call("toggle_flashlight", vslice![key]);
                    }
                } else {
                    let id = obj(&game, "layout")
                        .map(|layout| layout.get("id").stringify())
                        .unwrap_or_default();
                    io::light(&mut game, session, id, alive);
                }
            }
            _ => return false,
        }
        return true;
    }
    let Some(mut game) = game else { return true };
    if own & 8 != 0 && matches!(kind, 14 | 15 | 17 | 18 | 20 | 21 | 23) {
        return false;
    }
    match kind {
        8 if own & 16 == 0 => io::apply_seat(&mut bridge, &mut r, false),
        9 if own & 4 == 0 => {
            let number = r.read_varint();
            let elapsed = r.read_float_range(0., 1800., 15);
            let phase = r.read_bits(2);
            let standing = r.read_bits(8);
            let alive = r.read_bits(8);
            r.read_varint();
            let playable = r.read_bits(1) != 0;
            if r.exhausted {
                return true;
            }
            game.set("round_number", &number.to_variant());
            game.set("round_elapsed", &elapsed.to_variant());
            game.set("phase", &phase.to_variant());
            game.set("remote_standing", &standing.to_variant());
            game.set("remote_alive", &alive.to_variant());
            game.set("remote_playable", &playable.to_variant());
        }
        10 if own & 32 == 0 => {
            let number = r.read_varint();
            let began = r.read_bits(1) != 0;
            let winner = r.read_varint();
            if !r.exhausted {
                game.set("round_number", &number.to_variant());
                if began {
                    game.set("round_elapsed", &0.0f64.to_variant());
                }
                bridge.emit_signal("round_changed", vslice![number, began, winner]);
            }
        }
        11 => {
            let phase = r.read_bits(2);
            if !r.exhausted {
                game.set("phase", &phase.to_variant());
                bridge.emit_signal("phase_received", vslice![phase]);
            }
        }
        12 => {
            let id =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            let starting = r.read_bits(1) != 0;
            let blurb = PackedByteArray::from(r.read_bytes(256)).get_string_from_utf8();
            if !r.exhausted {
                bridge.emit_signal("special_received", vslice![id, starting, blurb]);
            }
        }
        13 if own & 64 == 0 => {
            let player = r.read_varint();
            let by = r.read_varint();
            let why =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            let weapon =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            io::fall(&bridge, &game, player, &mut r);
            if !r.exhausted {
                bridge.emit_signal("death_received", vslice![player, by, why, weapon]);
            }
        }
        14 => {
            let at = point(&mut r);
            let radius = r.read_float_range(0., 64., 12);
            if !r.exhausted {
                bridge.emit_signal("blast_received", vslice![at, radius]);
            }
        }
        15 => {
            let index = r.read_bits(8);
            let why =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            if !r.exhausted {
                bridge.emit_signal("collapse_received", vslice![index, why]);
            }
        }
        16 if own & 128 == 0 => {
            let player = r.read_varint();
            let weapon =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            if r.exhausted {
                return true;
            }
            let key = StringName::from(format!("u{player}").as_str());
            if let Some(mut who) = super::super::game::players(&game)
                .get(key)
                .and_then(|v| v.try_to::<Obj>().ok())
            {
                static PLAYER: Stock = Stock::new("sc_player.gd", &["note_dealt"]);
                let round = game.get("round_number");
                if PLAYER.own(&who) != 0 {
                    who.call("note_dealt", vslice![weapon, round]);
                } else {
                    let mut dealt = who.get("dealt").to::<Array<StringName>>();
                    if who.get("dealt_round") != round {
                        dealt.clear();
                        who.set("dealt_round", &round);
                    }
                    if !dealt.contains(&weapon) {
                        dealt.push(&weapon);
                    }
                }
            }
            bridge.emit_signal("armed_received", vslice![player, weapon]);
        }
        17 => {
            let text = PackedByteArray::from(r.read_bytes(256)).get_string_from_utf8();
            if !r.exhausted {
                bridge.emit_signal("notice_received", vslice![text]);
            }
        }
        18 => {
            let wire = crate::gs_net::chat::read(&bridge, &mut r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", vslice![wire]);
            }
        }
        20 => {
            let at = point(&mut r);
            let outcome = r.read_bits(2);
            let impulse = r.read_float_range(0., 40000., 12);
            if !r.exhausted {
                bridge.emit_signal("impact_received", vslice![at, outcome, impulse]);
            }
        }
        21 => {
            let mut at = Vector3::new(
                r.read_float32() as f32,
                r.read_float32() as f32,
                r.read_float32() as f32,
            );
            if !at.is_finite() {
                at = Vector3::ZERO
            }
            let killed = r.read_bits(1) != 0;
            let headshot = r.read_bits(1) != 0;
            if !r.exhausted {
                bridge.emit_signal("hit_received", vslice![at, killed, headshot]);
            }
        }
        23 => {
            let at = point(&mut r);
            let material = r.read_bits(3);
            if !r.exhausted {
                bridge.emit_signal("shatter_received", vslice![at, material]);
            }
        }
        _ => return false,
    }
    true
}
