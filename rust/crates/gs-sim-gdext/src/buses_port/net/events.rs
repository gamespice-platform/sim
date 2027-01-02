//! Reliable bowl messages. Decode the clock, blast, sound and requests at the bridge.
use crate::{game_frame::obj, gs_net::game_io as io, stock::Stock};
use godot::prelude::*;
use gs_sim_snapshot::Reader;
type Obj = Gd<Object>;
pub(super) const NOISES: [&str; 7] = [
    "hammer_swing",
    "hammer_hit",
    "crate_shove",
    "crate_break",
    "runner_hit",
    "runner_down",
    "bus_horn",
];

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new(
        "bfh_net_bridge.gd",
        &[
            "_on_event",
            "_on_request",
            "_apply_clock",
            "_apply_round",
            "_answer_watch",
            "_apply_seat",
            "_apply_death",
        ],
    );
    let Some((mut bridge, request, peer, kind, body)) =
        io::action(handler, message, &BRIDGE, "bfh")
    else {
        return false;
    };
    if obj(&bridge, "net").is_none_or(|net| net.get("is_server").booleanize() != request) {
        return true;
    }
    let mut reader = Reader::new(body.as_slice());
    let game = obj(&bridge, "game");
    let own = BRIDGE.own(&bridge);
    if request {
        match kind {
            0 => super::roster::admit(&mut bridge, peer),
            1 => io::say(&mut bridge, peer, &mut reader),
            2 if own & 16 == 0 => {
                let ask = reader.read_bits(2);
                let session = io::session(&bridge, peer);
                if !reader.exhausted
                    && session != 0
                    && let Some(mut spectate) = game.and_then(|g| obj(&g, "spectate"))
                {
                    let key = StringName::from(format!("u{session}").as_str());
                    if let Ok(result) = spectate.call("request", vslice![key, ask]).try_to::<Obj>()
                        && !result.get("ok").booleanize()
                        && let Some(error) = obj(&result, "error")
                    {
                        bridge.call("notice", vslice![peer, error.get("message")]);
                    }
                }
            }
            3 => {
                let Some(mut game) = game else { return false };
                let session = io::session(&bridge, peer);
                let key = StringName::from(format!("u{session}").as_str());
                let alive = game
                    .get("players")
                    .to::<godot::builtin::AnyDictionary>()
                    .get(&key)
                    .and_then(|v| v.try_to::<Obj>().ok())
                    .and_then(|p| obj(&p, "health"))
                    .is_some_and(|health| health.get("alive").booleanize());
                static GAME: Stock =
                    Stock::new("bfh_game.gd", &["toggle_flashlight", "flashlight_conf"]);
                if GAME.own(&game) != 0 || obj(&game, "flashlight_config").is_none() {
                    if session != 0 {
                        game.call("toggle_flashlight", vslice![key]);
                    }
                } else {
                    let id = game.get("bowl_id").stringify();
                    io::light(&mut game, session, id, alive);
                }
            }
            _ => return false,
        }
        return true;
    }
    let Some(mut game) = game else { return true };
    match kind {
        6 if own & 32 == 0 => io::apply_seat(&mut bridge, &mut reader, true),
        7 if own & 4 == 0 => {
            let number = reader.read_varint();
            let elapsed = reader.read_float_range(0., 900., 14);
            let cover = reader.read_bits(10);
            reader.read_bits(8);
            let playable = reader.read_bits(1) != 0;
            let drivers = reader.read_varint();
            let runners = reader.read_varint();
            if reader.exhausted {
                return true;
            }
            game.set("round_number", &number.to_variant());
            game.set("round_elapsed", &elapsed.to_variant());
            game.set("remote_cover", &cover.to_variant());
            game.set("remote_playable", &playable.to_variant());
            game.set(
                "remote_rounds",
                &vdict! {1i64 => drivers,2i64 => runners}.to_variant(),
            );
        }
        8 if own & 8 == 0 => {
            let number = reader.read_varint();
            let began = reader.read_bits(1) != 0;
            let winner = reader.read_bits(2);
            if reader.exhausted {
                return true;
            }
            game.set("round_number", &number.to_variant());
            if began {
                game.set("round_elapsed", &0.0f64.to_variant());
            }
            bridge.emit_signal("round_changed", vslice![number, began, winner]);
            if began {
                game.emit_signal("round_began", vslice![number]);
            } else {
                game.emit_signal("round_over", vslice![number, winner]);
            }
        }
        9 if own & 64 == 0 => {
            let session = reader.read_varint();
            let by = reader.read_varint();
            io::fall(&bridge, &game, session, &mut reader);
            if !reader.exhausted {
                bridge.emit_signal("death_received", vslice![session, by]);
                let key = StringName::from(format!("u{session}").as_str());
                let killer = if by > 0 {
                    StringName::from(format!("u{by}").as_str())
                } else {
                    StringName::default()
                };
                game.emit_signal("player_died", vslice![key, killer]);
            }
        }
        10 => {
            let [x, y, z] = reader.read_vec3_range(-256., 256., 24);
            let at = Vector3::new(x, y, z);
            let radius = reader.read_float_range(0., 64., 12);
            if !reader.exhausted {
                bridge.emit_signal("blast_received", vslice![at, radius]);
                game.emit_signal("barrel_exploded", vslice![at, radius]);
            }
        }
        11 => {
            let text = PackedByteArray::from(reader.read_bytes(256)).get_string_from_utf8();
            if !reader.exhausted {
                bridge.emit_signal("notice_received", vslice![text]);
            }
        }
        12 => {
            let wire = crate::gs_net::chat::read(&bridge, &mut reader);
            if !reader.exhausted {
                bridge.emit_signal("chat_received", vslice![wire]);
            }
        }
        13 => {
            let index = reader.read_bits(5);
            let [x, y, z] = reader.read_vec3_range(-256., 256., 24);
            if !reader.exhausted
                && let Some(name) = NOISES.get(index as usize)
            {
                game.emit_signal(
                    "noise",
                    vslice![StringName::from(*name), Vector3::new(x, y, z)],
                );
            }
        }
        _ => return super::roster::receive(&mut bridge, &mut game, kind, &mut reader),
    }
    true
}
