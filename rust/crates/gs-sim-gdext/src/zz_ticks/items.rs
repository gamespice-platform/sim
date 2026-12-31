//! The item, round and map events sent at the point of change and applied on arrival.
use super::signals::{broadcast, peer, session, tell};
use super::{GSSimZzNetworkNode, Obj, at, int, num, obj, real};
use crate::net_bits::stream::write_text;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
use std::f64::consts::PI;

pub(super) fn text(r: &mut Reader, limit: i64) -> GString {
    PackedByteArray::from(r.read_bytes(limit)).get_string_from_utf8()
}

pub(super) fn name(r: &mut Reader) -> StringName {
    StringName::from(&text(r, 64))
}

pub(super) fn point(r: &mut Reader) -> Vector3 {
    let [x, y, z] = r.read_vec3_range(-1024.0, 1024.0, 24);
    Vector3::new(x, y, z)
}

pub(super) fn write_point(w: &mut Writer, p: Vector3) {
    w.write_vec3_range([p.x, p.y, p.z], -1024.0, 1024.0, 24);
}

fn place(r: &mut Reader) -> Transform3D {
    let origin = point(r);
    let [x, y, z, w] = r.read_quaternion(9);
    Transform3D::new(Basis::from_quaternion(Quaternion::new(x, y, z, w)), origin)
}

fn write_place(w: &mut Writer, at: Transform3D) {
    write_point(w, at.origin);
    let q = at.basis.get_quaternion();
    w.write_quaternion([q.x, q.y, q.z, q.w], 9);
}

fn drops(game: &Obj) -> Option<Obj> {
    obj(game, "weapon_layer").and_then(|layer| obj(&layer, "drops"))
}

fn round_body(
    number: i64,
    began: bool,
    won: bool,
    why: GString,
    next: f64,
    map: GString,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_bits(i64::from(won), 1);
    write_text(&mut w, &why.to_string(), 256);
    w.write_varint(((next * 10.0).round() as i64 + 1).max(0));
    write_text(&mut w, &map.to_string(), 256);
    PackedByteArray::from(w.bytes)
}

fn drop_body(
    id: i64,
    state: &VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    seconds: f64,
    rest: bool,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(
        &mut w,
        &state.get("id").unwrap_or_default().stringify().to_string(),
        64,
    );
    for key in ["magazine", "reserve"] {
        w.write_varint((real(&state.get(key).unwrap_or_default()) as i64).max(0));
    }
    write_place(&mut w, at);
    w.write_vec3_range([velocity.x, velocity.y, velocity.z], -80.0, 80.0, 14);
    w.write_varint(seconds.max(0.0).ceil() as i64);
    w.write_bits(i64::from(rest), 1);
    PackedByteArray::from(w.bytes)
}

fn gone(id: i64, by: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(by.max(0));
    PackedByteArray::from(w.bytes)
}

fn change(bridge: Obj, id: i64) {
    let Some(mut layer) = obj(&bridge, "game").and_then(|game| drops(&game)) else {
        return;
    };
    let Ok(pose) = layer
        .call("pose_of", &[id.to_variant()])
        .try_to::<VarDictionary>()
    else {
        return;
    };
    if pose.is_empty() {
        return;
    }
    let Some(state) = pose
        .get("state")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let Some(rules) = obj(&layer, "rules") else {
        return;
    };
    let at = pose
        .get("at")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    let velocity = pose
        .get("velocity")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    let rest = pose.get("rest").is_some_and(|v| v.booleanize());
    broadcast(
        bridge,
        53,
        drop_body(id, &state, at, velocity, num(&rules, "lifetime"), rest),
    );
}

fn support(map: &mut Obj, index: i64) {
    static MAP: crate::stock::Stock = crate::stock::Stock::new("zz_map.gd", &["break_support"]);
    if !MAP.extends(map) || MAP.own(map) != 0 {
        map.call("break_support", vslice![index]);
        return;
    }
    let Some(mut support) = map
        .get("supports")
        .try_to::<Array<Obj>>()
        .ok()
        .and_then(|all| all.get(index as usize))
    else {
        return;
    };
    if crate::zz_own::says_again(&support, &["apply_broken", "_go"]) {
        support.call("apply_broken", &[]);
    } else {
        crate::zz_shot_hits::props::broken(&mut support, Vector3::ZERO);
    }
}

fn npc_net_id(bridge: &mut Obj, entity: i64) -> i64 {
    static BRIDGE: crate::stock::Stock =
        crate::stock::Stock::new("zz_net_bridge.gd", &["_npc_net_id"]);
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) != 0 {
        return real(&bridge.call("_npc_net_id", vslice![entity])) as i64;
    }
    let Some(mut horde) = obj(bridge, "game").and_then(|game| obj(&game, "horde")) else {
        return 0;
    };
    let npc = if crate::zz_own::says_again(&horde, &["npc_for_entity"]) {
        horde
            .call("npc_for_entity", vslice![entity])
            .try_to::<Obj>()
            .ok()
    } else {
        crate::zz_asks::dict(&horde, "_by_entity")
            .get(entity)
            .and_then(|v| v.try_to::<Obj>().ok())
    };
    npc.and_then(|npc| crate::zz_asks::dict(bridge, "_zombie_nets").get(int(&npc, "instance_id")))
        .and_then(|v| v.try_to::<Obj>().ok())
        .and_then(|net| obj(&net, "identity"))
        .map_or(0, |identity| int(&identity, "net_id"))
}

fn loot_label(loot: &mut Obj, kind: &StringName, item: &StringName) -> Variant {
    static LOOT: crate::stock::Stock = crate::stock::Stock::new("zz_loot.gd", &["shown"]);
    if !LOOT.extends(loot) || LOOT.own(loot) != 0 {
        return loot.call("shown", vslice![kind, item]);
    }
    if kind == &StringName::from("box")
        && let Some(game) = obj(loot, "game")
        && let Some(mut boxes) = obj(&game, "boxes")
    {
        if crate::zz_own::says_again(&boxes, &["shown_item"]) {
            return boxes.call("shown_item", vslice![item]);
        }
        if obj(&game, "config").is_some_and(|config| !config.get("box_labels").booleanize()) {
            return StringName::from("unknown").to_variant();
        }
    }
    item.to_variant()
}

pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) -> bool {
    match kind {
        4 => {
            let id = r.read_varint();
            let team = r.read_varint().to_variant();
            if !r.exhausted {
                let key = StringName::from(format!("u{id}").as_str()).to_variant();
                crate::zz_asks::dict(game, "sides").set(&key, &team);
                if let Some(mut player) = crate::zz_asks::player(game, &key) {
                    player.set("team", &team);
                }
                bridge.emit_signal("roster_changed", &[id.to_variant()]);
            }
        }
        6 => {
            let round = r.read_varint();
            let began = r.read_bits(1) != 0;
            let won = r.read_bits(1) != 0;
            let why = text(r, 256);
            let next = (r.read_varint() - 1) as f64 / 10.0;
            let map = text(r, 256);
            if !r.exhausted {
                game.set("round_number", &round.to_variant());
                game.set(
                    "remote_next_round",
                    &(if began { -1.0 } else { next.max(-1.0) }).to_variant(),
                );
                game.set(
                    "remote_next_map",
                    &(if began {
                        StringName::new()
                    } else {
                        StringName::from(&map)
                    })
                    .to_variant(),
                );
                if began {
                    game.set("phase_elapsed", &0.0.to_variant());
                    game.set("survival_elapsed", &0.0.to_variant());
                    if crate::zz_own::says_again(game, &["_reset_objectives"]) {
                        game.call("_reset_objectives", &[]);
                    } else {
                        let count = crate::zz_asks::dict(game, "map_doc")
                            .get("objectives")
                            .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
                            .map_or(0, |rows| rows.len());
                        let mut states = game.get("objective_states").to::<Array<StringName>>();
                        let mut progress = game.get("objective_progress").to::<Array<f64>>();
                        states.clear();
                        progress.clear();
                        states.resize(count, &StringName::from("waiting"));
                        progress.resize(count, 0.);
                    }
                }
                bridge.emit_signal(
                    "round_changed",
                    &[
                        round.to_variant(),
                        began.to_variant(),
                        won.to_variant(),
                        why.to_variant(),
                    ],
                );
            }
        }
        9 => {
            let id = r.read_varint();
            let weapon = name(r);
            if !r.exhausted {
                let key = StringName::from(format!("u{id}").as_str()).to_variant();
                if let Some(mut player) = crate::zz_asks::player(game, &key) {
                    let mut dealt = player.get("dealt").to::<Array<StringName>>();
                    let round = game.get("round_number");
                    if weapon.is_empty() {
                        dealt.clear();
                    } else if crate::zz_own::says_again(&player, &["note_dealt"]) {
                        player.call("note_dealt", &[weapon.to_variant(), round]);
                    } else {
                        if player.get("dealt_round") != round {
                            dealt.clear();
                            player.set("dealt_round", &round);
                        }
                        if !dealt.contains(&weapon) {
                            dealt.push(&weapon);
                        }
                    }
                }
                bridge.emit_signal("armed_received", &[id.to_variant(), weapon.to_variant()]);
            }
        }
        15 | 19 => {
            let player = r.read_varint();
            let by = r.read_varint();
            let why = name(r);
            let by_kind = name(r);
            r.read_bytes(64);
            if !r.exhausted {
                if kind == 15 {
                    bridge.emit_signal(
                        "downed_received",
                        &[
                            player.to_variant(),
                            by.to_variant(),
                            why.to_variant(),
                            by_kind.to_variant(),
                        ],
                    );
                } else {
                    bridge.emit_signal("unpin_received", &[player.to_variant(), why.to_variant()]);
                }
            }
        }
        18 => {
            let player = r.read_varint();
            let npc = r.read_varint();
            let kind = name(r);
            if !r.exhausted {
                bridge.emit_signal(
                    "pin_received",
                    &[player.to_variant(), npc.to_variant(), kind.to_variant()],
                );
            }
        }
        20 => {
            let id = r.read_varint();
            let kind = name(r);
            let item = name(r);
            let at = point(r);
            let price = r.read_varint();
            if !r.exhausted {
                bridge.emit_signal(
                    "loot_added",
                    &[
                        id.to_variant(),
                        kind.to_variant(),
                        item.to_variant(),
                        at.to_variant(),
                    ],
                );
                if price > 0 {
                    bridge.emit_signal("loot_priced", &[id.to_variant(), price.to_variant()]);
                }
            }
        }
        21 | 55 => {
            let id = r.read_varint();
            let by = r.read_varint();
            if !r.exhausted {
                if kind == 21 {
                    bridge.emit_signal("loot_removed", &[id.to_variant(), by.to_variant()]);
                } else if let Some(mut layer) = drops(game) {
                    crate::gs_net::drop_mirror::removed(&mut layer, id);
                }
            }
        }
        22 => {
            let player = r.read_varint();
            let kind = name(r);
            let title = text(r, 64);
            let message = text(r, 256);
            if !r.exhausted {
                bridge.emit_signal(
                    "box_received",
                    &[
                        player.to_variant(),
                        kind.to_variant(),
                        title.to_variant(),
                        message.to_variant(),
                    ],
                );
            }
        }
        23 => {
            let id = r.read_varint();
            let kind = name(r);
            let at = point(r);
            let radius = r.read_float_range(0.0, 64.0, 12);
            let seconds = r.read_float_range(0.0, 600.0, 14);
            let height = r.read_float_range(0.0, 16.0, 8);
            if !r.exhausted {
                bridge.emit_signal(
                    "hazard_added",
                    &[
                        id.to_variant(),
                        kind.to_variant(),
                        at.to_variant(),
                        radius.to_variant(),
                        seconds.to_variant(),
                        height.to_variant(),
                    ],
                );
            }
        }
        30 => {
            let gate = text(r, 64).to_variant();
            if !r.exhausted
                && let Some(mut map) = obj(game, "map")
            {
                #[cfg(feature = "survivors")]
                if !crate::zz_own::says_again(&map, &["open_gate"]) {
                    crate::zz_rules::GSSimZzRules::clear_gate(map, gate.to());
                } else {
                    map.call("open_gate", std::slice::from_ref(&gate));
                }
                #[cfg(not(feature = "survivors"))]
                map.call("open_gate", std::slice::from_ref(&gate));
                bridge.emit_signal("gate_received", &[gate]);
            }
        }
        36 => {
            let id = text(r, 64);
            let fraction = r.read_bits(8) as f64 / 255.0;
            let intact = r.read_bits(1) != 0;
            if !r.exhausted {
                #[cfg(all(
                    feature = "survivors",
                    feature = "crowd",
                    feature = "threat",
                    feature = "brain"
                ))]
                crate::zz::boards::apply(game, id, fraction, intact);
                #[cfg(not(all(
                    feature = "survivors",
                    feature = "crowd",
                    feature = "threat",
                    feature = "brain"
                )))]
                game.call("apply_barricade", vslice![id, fraction, intact]);
            }
        }
        38 => {
            let id = r.read_varint();
            let at = point(r);
            let yaw = r.read_float_range(-PI, PI, 10);
            let seconds = r.read_float_range(0.0, 600.0, 14);
            if !r.exhausted {
                bridge.emit_signal(
                    "turret_added",
                    &[
                        id.to_variant(),
                        at.to_variant(),
                        yaw.to_variant(),
                        seconds.to_variant(),
                    ],
                );
            }
        }
        46 => {
            let id = r.read_varint();
            let model = r.read_varint();
            let offset = point(r);
            let alive = r.read_bits(1) != 0;
            let mover = r.read_varint() - 1;
            if !r.exhausted
                && let Some(mut map) = obj(game, "map")
            {
                #[cfg(all(
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "volumes",
                    feature = "movers"
                ))]
                crate::zz::mechanics::events::map_copy(&mut map, id, model, offset, alive, mover);
                #[cfg(not(all(
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "volumes",
                    feature = "movers"
                )))]
                map.call("apply_copy", vslice![id, model, offset, alive, mover]);
            }
        }
        51 => {
            let id = r.read_varint().to_variant();
            if !r.exhausted
                && let Some(mut map) = obj(game, "map")
            {
                support(&mut map, id.to());
                bridge.emit_signal("support_received", &[id]);
            }
        }
        53 => {
            let id = r.read_varint();
            let mut state = VarDictionary::new();
            state.set("id", &name(r));
            state.set("magazine", r.read_varint());
            state.set("reserve", r.read_varint());
            let at = place(r);
            let [x, y, z] = r.read_vec3_range(-80.0, 80.0, 14);
            let seconds = r.read_varint() as f64;
            let rest = r.read_bits(1) != 0;
            if !r.exhausted
                && let Some(mut layer) = drops(game)
            {
                crate::gs_net::drop_mirror::dropped(
                    &mut layer,
                    id,
                    state,
                    at,
                    Vector3::new(x, y, z),
                    seconds,
                    rest,
                );
            }
        }
        54 => {
            let id = r.read_varint();
            let at = place(r);
            if !r.exhausted
                && let Some(mut layer) = drops(game)
            {
                crate::gs_net::drop_mirror::settled(&mut layer, id, at);
            }
        }
        _ => return false,
    }
    true
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn _on_round_began(this: Gd<Self>, number: i64, _map_id: StringName) {
        broadcast(
            this.upcast(),
            6,
            round_body(number, true, false, GString::new(), -1.0, GString::new()),
        );
    }

    #[func(gd_self)]
    fn _on_round_over(this: Gd<Self>, number: i64, won: bool, why: GString) {
        let bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let next = obj(&game, "match_node")
            .and_then(|node| obj(&node, "rules"))
            .map_or(-1.0, |rules| num(&rules, "intermission_sec"));
        broadcast(
            bridge,
            6,
            round_body(
                number,
                false,
                won,
                why,
                next,
                game.get("next_map_id").stringify(),
            ),
        );
    }

    #[func(gd_self)]
    fn _on_phase_changed(this: Gd<Self>, phase: i64) {
        let mut w = Writer::new();
        w.write_bits(phase.clamp(0, 7), 3);
        broadcast(this.upcast(), 7, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_possession_changed(this: Gd<Self>, player_id: StringName, npc_id: i64) {
        let mut bridge = this.upcast::<Object>();
        let to = peer(&bridge, session(&player_id));
        if to <= 0
            || !bridge
                .get("_ready_peers")
                .call("has", &[to.to_variant()])
                .booleanize()
        {
            return;
        }
        let net = at(&bridge.get("_zombie_nets"), &npc_id.to_variant())
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|net| obj(&net, "identity"))
            .map_or(0, |identity| int(&identity, "net_id"));
        let mut w = Writer::new();
        w.write_varint(net);
        tell(&mut bridge, to, 58, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn announce_armed(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        write_text(&mut w, &weapon_id.to_string(), 64);
        broadcast(this.upcast(), 9, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_pin(this: Gd<Self>, victim: StringName, kind: StringName, attacker: i64) {
        let mut bridge = this.upcast::<Object>();
        let npc = npc_net_id(&mut bridge, attacker);
        let mut w = Writer::new();
        w.write_varint(session(&victim));
        w.write_varint(npc);
        write_text(&mut w, &kind.to_string(), 64);
        broadcast(bridge, 18, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_unpin(this: Gd<Self>, victim: StringName, _kind: StringName, why: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&victim));
        w.write_varint(0);
        write_text(&mut w, &why.to_string(), 64);
        write_text(&mut w, "", 64);
        write_text(&mut w, "", 64);
        broadcast(this.upcast(), 19, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_loot_added(this: Gd<Self>, id: i64, kind: StringName, item: StringName, at: Vector3) {
        let bridge = this.upcast::<Object>();
        let Some(mut loot) = obj(&bridge, "game").and_then(|game| obj(&game, "loot")) else {
            return;
        };
        let shown = loot_label(&mut loot, &kind, &item);
        let price = if crate::zz_own::says_again(&loot, &["price_of"]) {
            real(&loot.call("price_of", vslice![id])) as i64
        } else {
            crate::zz_asks::dict(&loot, "entries")
                .get(id)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .and_then(|row| row.get("price"))
                .map_or(0, |v| real(&v) as i64)
        };
        let mut w = Writer::new();
        w.write_varint(id);
        write_text(&mut w, &kind.to_string(), 64);
        write_text(&mut w, &shown.stringify().to_string(), 64);
        write_point(&mut w, at);
        w.write_varint(price.max(0));
        broadcast(bridge, 20, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_loot_removed(this: Gd<Self>, id: i64, by: StringName) {
        broadcast(
            this.upcast(),
            21,
            gone(
                id,
                if by.to_string().starts_with("u") {
                    session(&by)
                } else {
                    0
                },
            ),
        );
    }

    #[func(gd_self)]
    fn _on_box(
        this: Gd<Self>,
        id: StringName,
        type_id: StringName,
        title: GString,
        message: GString,
    ) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        write_text(&mut w, &type_id.to_string(), 64);
        write_text(&mut w, &title.to_string(), 64);
        write_text(&mut w, &message.to_string(), 256);
        broadcast(this.upcast(), 22, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_hazard(
        this: Gd<Self>,
        id: i64,
        kind: StringName,
        at: Vector3,
        radius: f64,
        seconds: f64,
        height: f64,
    ) {
        let mut w = Writer::new();
        w.write_varint(id);
        write_text(&mut w, &kind.to_string(), 64);
        write_point(&mut w, at);
        w.write_float_range(radius.clamp(0.0, 64.0), 0.0, 64.0, 12);
        w.write_float_range(seconds.clamp(0.0, 600.0), 0.0, 600.0, 14);
        w.write_float_range(height.clamp(0.0, 16.0), 0.0, 16.0, 8);
        broadcast(this.upcast(), 23, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_turret(this: Gd<Self>, id: i64, at: Vector3, yaw: f64, seconds: f64) {
        let mut w = Writer::new();
        w.write_varint(id);
        write_point(&mut w, at);
        w.write_float_range(godot::global::wrapf(yaw, -PI, PI), -PI, PI, 10);
        w.write_float_range(seconds.clamp(0.0, 600.0), 0.0, 600.0, 14);
        broadcast(this.upcast(), 38, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_barricade(this: Gd<Self>, id: GString, fraction: f64, intact: bool) {
        let mut w = Writer::new();
        write_text(&mut w, &id.to_string(), 64);
        w.write_bits((fraction.clamp(0.0, 1.0) * 255.0).round() as i64, 8);
        w.write_bits(i64::from(intact), 1);
        broadcast(this.upcast(), 36, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_copy(this: Gd<Self>, id: i64, model: i64, offset: Vector3, alive: bool) {
        let bridge = this.upcast::<Object>();
        let mover = obj(&bridge, "game")
            .and_then(|game| obj(&game, "map"))
            .and_then(|map| obj(&map, "mechanics"))
            .map_or(-1, |mut mechanics| {
                #[cfg(all(
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "volumes",
                    feature = "movers"
                ))]
                return crate::zz::mechanics::events::copy_index(&mut mechanics, id);
                #[cfg(not(all(
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "volumes",
                    feature = "movers"
                )))]
                real(&mechanics.call("copy_mover_index", &[id.to_variant()])) as i64
            });
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_varint(model);
        write_point(&mut w, offset);
        w.write_bits(i64::from(alive), 1);
        w.write_varint((mover + 1).max(0));
        broadcast(bridge, 46, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _weapon_drop_body(
        _this: Gd<Self>,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        seconds: f64,
        rest: bool,
    ) -> PackedByteArray {
        drop_body(id, &state, at, velocity, seconds, rest)
    }

    #[func(gd_self)]
    fn _on_drop(
        this: Gd<Self>,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        _owner: i64,
    ) {
        let bridge = this.upcast::<Object>();
        let Some(rules) = obj(&bridge, "game")
            .and_then(|game| drops(&game))
            .and_then(|layer| obj(&layer, "rules"))
        else {
            return;
        };
        broadcast(
            bridge,
            53,
            drop_body(id, &state, at, velocity, num(&rules, "lifetime"), false),
        );
    }

    #[func(gd_self)]
    fn _on_drop_pushed(
        this: Gd<Self>,
        id: i64,
        _at: Transform3D,
        _velocity: Vector3,
        _spin: Vector3,
    ) {
        change(this.upcast(), id);
    }

    #[func(gd_self)]
    fn _on_drop_ammo(this: Gd<Self>, id: i64, _state: VarDictionary) {
        change(this.upcast(), id);
    }

    #[func(gd_self)]
    fn _on_drop_settled(this: Gd<Self>, id: i64, at: Transform3D) {
        let mut w = Writer::new();
        w.write_varint(id);
        write_place(&mut w, at);
        broadcast(this.upcast(), 54, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_drop_removed(this: Gd<Self>, id: i64, taker: i64) {
        broadcast(this.upcast(), 55, gone(id, taker));
    }
}
