//! The bridge's common events take the body from the registry as a borrowed bit cursor.
//! Scene creation, map installation and other game-specific receivers use the typed event.
use super::{GSSimZzNetworkNode, Obj, flag, hear_props, int, num, obj, real, seconds};
use crate::net_bits::stream::GSSimNetReader;
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

static BRIDGE: Stock = Stock::new("zz_net_bridge.gd", &["_on_event"]);
const TWISTS: [&str; 5] = ["", "sprinters", "swarm", "heavies", "hunters"];

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let Some(bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge)
        || BRIDGE.own(&bridge) != 0
        || handler.method_name().is_none_or(|name| name != "_on_event")
    {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    if crate::net_packets::stock_name(&message).is_none_or(|name| name.stringify() != "zz.event") {
        return false;
    }
    event(bridge, message);
    true
}

fn event(mut bridge: Obj, message: Obj) {
    let Some(mut game) = obj(&bridge, "game") else {
        return;
    };
    if !obj(&bridge, "net").is_some_and(|net| !flag(&net, "is_server")) {
        return;
    }
    let kind = int(&message, "kind");
    let Ok(body) = message.get("body").try_to::<PackedByteArray>() else {
        return;
    };
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if let Ok(codec) = bridge
        .get("_zz_codec")
        .try_to::<Gd<crate::zz::events::GSSimZzEvents>>()
        && crate::zz::events::GSSimZzEvents::hear(codec, bridge.clone(), kind, body.clone())
    {
        return;
    }
    let mut r = Reader::new(body.as_slice());
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if super::items::receive(&mut bridge, &mut game, kind, &mut r) {
        return;
    }
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if super::people::receive(&mut bridge, &mut game, kind, &mut r) {
        return;
    }
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if super::receive::receive(&mut bridge, &mut game, kind, &mut r) {
        return;
    }
    match kind {
        5 => apply_clock(&mut game, clock(&mut r)),
        7 => {
            let phase = r.read_bits(3).to_variant();
            if !r.exhausted {
                game.set("phase", &phase);
                game.set("phase_elapsed", &0.0.to_variant());
                bridge.emit_signal("phase_received", &[phase]);
            }
        }
        10 => {
            let text = PackedByteArray::from(r.read_bytes(256)).get_string_from_utf8();
            if !r.exhausted {
                bridge.emit_signal("notice_received", &[text.to_variant()]);
            }
        }
        16 | 43 => {
            let id = r.read_varint();
            let other = r.read_varint();
            if !r.exhausted {
                let signal = if kind == 16 {
                    "revived_received"
                } else {
                    "defibbed_received"
                };
                bridge.emit_signal(signal, &[id.to_variant(), other.to_variant()]);
            }
        }
        17 | 33 => {
            let signal = if kind == 17 {
                "rescued_received"
            } else {
                "ammo_received"
            };
            bridge.emit_signal(signal, &[r.read_varint().to_variant()]);
        }
        24 | 40 => {
            let id = r.read_varint();
            if !r.exhausted {
                let signal = if kind == 24 {
                    "hazard_removed"
                } else {
                    "turret_removed"
                };
                bridge.emit_signal(signal, &[id.to_variant()]);
            }
        }
        28 => {
            let id = r.read_varint();
            let seconds = r.read_float_range(0.0, 120.0, 12);
            if !r.exhausted {
                bridge.emit_signal("bile_received", &[id.to_variant(), seconds.to_variant()]);
            }
        }
        29 => {
            let index = r.read_varint();
            let state = r.read_bits(2);
            if !r.exhausted {
                set_objective(&game, index, state);
                bridge.emit_signal(
                    "objective_received",
                    &[index.to_variant(), state.to_variant()],
                );
            }
        }
        35 => {
            let mut state = survival(&mut r);
            if !r.exhausted {
                state.remove("ok");
                game.set("remote_survival", &state.to_variant());
            }
        }
        45 => {
            let percent = r.read_bits(7);
            if !r.exhausted {
                game.set(
                    "remote_nav",
                    &(if percent > 100 { -1 } else { percent }).to_variant(),
                );
            }
        }
        58 => {
            let id = r.read_varint();
            if !r.exhausted {
                bridge.emit_signal("possess_received", &[id.to_variant()]);
            }
        }
        61 => {
            let id = r.read_varint();
            let code = r.read_bits(3);
            let [x, y, z] = r.read_vec3_range(-1024.0, 1024.0, 24);
            if !r.exhausted {
                if code >= 4 {
                    bridge.emit_signal("body_heard", &[id.to_variant(), code.to_variant()]);
                } else if code >= 2 {
                    bridge.emit_signal(
                        "grenade_heard",
                        &[id.to_variant(), (code == 2).to_variant()],
                    );
                } else {
                    bridge.emit_signal(
                        "hand_heard",
                        &[
                            id.to_variant(),
                            (code == 1).to_variant(),
                            Vector3::new(x, y, z).to_variant(),
                        ],
                    );
                }
            }
        }
        64 => hear_props(&bridge, body),
        _ => {}
    }
}

fn set_objective(game: &Obj, index: i64, state: i64) {
    let states = game.get("objective_states");
    if index < 0 || index >= crate::net_glue::len(&states) {
        return;
    }
    let state = StringName::from(match state {
        0 => "waiting",
        1 => "holding",
        _ => "done",
    });
    states.call("set", &[index.to_variant(), state.to_variant()]);
}

fn apply_clock(game: &mut Obj, clock: VarDictionary) {
    if !clock.get("ok").is_some_and(|v| v.booleanize()) {
        return;
    }
    for (field, key) in [
        ("round_number", "round"),
        ("phase", "phase"),
        ("phase_elapsed", "elapsed"),
        ("survival_elapsed", "held"),
        ("survival_goal", "goal"),
        ("remote_alive", "alive"),
        ("remote_grace_left", "grace_left"),
        ("remote_playable", "playable"),
    ] {
        game.set(field, &clock.get(key).unwrap_or_default());
    }
    let goal = num(game, "survival_goal");
    let left = if goal > 0.0 {
        (goal - num(game, "survival_elapsed")).max(0.0)
    } else {
        -1.0
    };
    game.set("remote_seconds_left", &left.to_variant());
    let index = real(&clock.get("objective").unwrap_or_default()) as i64;
    let state = real(&clock.get("objective_state").unwrap_or_default()) as i64;
    if index < 0 || index >= crate::net_glue::len(&game.get("objective_states")) {
        return;
    }
    set_objective(game, index, state);
    if state == 1 {
        let ends = real(&clock.get("objective_ends").unwrap_or_default());
        let at = crate::zz_asks::now(game) + ends;
        game.get("objective_progress")
            .call("set", &[index.to_variant(), at.to_variant()]);
    }
}

fn clock(r: &mut Reader) -> VarDictionary {
    let mut row = VarDictionary::new();
    row.set("round", r.read_varint());
    row.set("phase", r.read_bits(3));
    for field in ["elapsed", "held", "goal"] {
        row.set(field, r.read_varint() as f64 / 100.0);
    }
    row.set("alive", r.read_varint());
    row.set("playable", r.read_bits(1) != 0);
    row.set("objective", r.read_varint() - 1);
    row.set("objective_state", r.read_bits(2));
    row.set("objective_ends", r.read_varint() as f64 / 100.0);
    row.set("grace_left", r.read_varint() as f64 / 100.0);
    row.set("ok", !r.exhausted);
    row
}

fn survival(r: &mut Reader) -> VarDictionary {
    let mut row = VarDictionary::new();
    row.set("style", r.read_bits(2));
    row.set("stage", r.read_bits(2));
    row.set("index", r.read_varint());
    row.set("count", r.read_varint());
    let left = r.read_varint() as f64 / 100.0 - 1.0;
    row.set("left", if left > -0.5 { left } else { -1.0 });
    row.set("remaining", r.read_varint() - 1);
    let twist = r.read_bits(3) as usize;
    row.set("twist", TWISTS.get(twist).copied().unwrap_or_default());
    let daylight = r.read_float_range(0.0, 2.0, 8) - 1.0;
    row.set("daylight", if daylight > -0.5 { daylight } else { -1.0 });
    row.set("ok", !r.exhausted);
    row
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        if crate::net_packets::stock_name(&message)
            .is_some_and(|name| name.stringify() == "zz.event")
        {
            event(this.upcast(), message);
        }
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn write_clock(
        round_number: i64,
        phase: i64,
        elapsed: f64,
        held: f64,
        goal: f64,
        alive: i64,
        playable: bool,
        objective: i64,
        objective_state: i64,
        objective_ends: f64,
        grace_left: f64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(round_number);
        w.write_bits(phase.clamp(0, 7), 3);
        for value in [elapsed, held, goal] {
            seconds(&mut w, value);
        }
        w.write_varint(alive.max(0));
        w.write_bits(i64::from(playable), 1);
        w.write_varint((objective + 1).max(0));
        w.write_bits(objective_state.clamp(0, 3), 2);
        seconds(&mut w, objective_ends);
        seconds(&mut w, grace_left);
        PackedByteArray::from(w.bytes)
    }

    #[func]
    fn read_clock(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(clock)
    }

    #[func]
    fn write_survival(state: VarDictionary) -> PackedByteArray {
        super::survival_body(&state.to_variant())
    }

    #[func]
    fn read_survival(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(survival)
    }

    #[func]
    pub(super) fn write_nav(percent: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(
            if percent < 0 {
                127
            } else {
                percent.clamp(0, 100)
            },
            7,
        );
        PackedByteArray::from(w.bytes)
    }

    #[func]
    fn read_nav(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            let value = r.read_bits(7);
            let mut row = VarDictionary::new();
            row.set("percent", if value > 100 { -1 } else { value });
            row.set("ok", !r.exhausted);
            row
        })
    }

    #[func]
    fn write_ask_spectate(direction: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(direction.clamp(-1, 1) + 1, 2);
        PackedByteArray::from(w.bytes)
    }

    #[func]
    fn read_ask_spectate(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            let mut row = VarDictionary::new();
            row.set("direction", r.read_bits(2).clamp(0, 2) - 1);
            row.set("ok", !r.exhausted);
            row
        })
    }
}
