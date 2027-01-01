//! Zombie Zone's wire producers are connected once. Their tick and shot events then
//! encode directly to the native transport, with the same per-bridge pacing.
use super::{GSSimZzNetworkNode, Obj, at, flag, int, num, obj, real, survival_body};
use crate::net_bits::stream::write_text;
use crate::stock::Stock;
use crate::zz::events::GSSimZzEvents;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, Time};
use godot::prelude::*;
use gs_sim_snapshot::Writer;

static HOOKS: Stock = Stock::new(
    "zz_net_bridge.gd",
    &["_broadcast", "_tell", "splat", "_map_fx"],
);

pub(super) fn codec(bridge: &Obj) -> Option<Gd<GSSimZzEvents>> {
    bridge.get("_zz_codec").try_to().ok()
}

pub(super) fn broadcast(mut bridge: Obj, kind: i64, body: PackedByteArray) {
    if HOOKS.own(&bridge) & 1 != 0 {
        bridge.call("_broadcast", &[kind.to_variant(), body.to_variant()]);
    } else if let Some(mut factory) = obj(&bridge, "ZzEvent") {
        super::super::broadcast_body(&mut bridge, &mut factory, kind, &body);
    }
}

pub(super) fn tell(bridge: &mut Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if peer <= 0 || body.is_empty() {
        return;
    }
    if HOOKS.own(bridge) & 2 != 0 {
        bridge.call(
            "_tell",
            &[peer.to_variant(), kind.to_variant(), body.to_variant()],
        );
    } else if let (Some(mut net), Some(mut factory)) = (obj(bridge, "net"), obj(bridge, "ZzEvent"))
    {
        super::super::tell_one(bridge, &mut net, &mut factory, peer, kind, body);
    }
}

pub(super) fn session(id: &StringName) -> i64 {
    let text = id.to_string();
    text.strip_prefix("u")
        .unwrap_or(&text)
        .parse()
        .unwrap_or_default()
}

pub(super) fn peer(bridge: &Obj, id: i64) -> i64 {
    at(&bridge.get("_peer_of_player"), &id.to_variant()).map_or(0, |v| real(&v) as i64)
}

pub(super) fn number(id: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    PackedByteArray::from(w.bytes)
}

fn pair(id: &StringName, by: &StringName) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(session(id));
    w.write_varint(if by.to_string().starts_with("u") {
        session(by).max(0)
    } else {
        0
    });
    PackedByteArray::from(w.bytes)
}

fn budget(bridge: &mut Obj, clock: &str, held: &str, rate: f64) -> bool {
    let now = Time::singleton().get_ticks_msec() as f64 * 0.001;
    let count = (num(bridge, held) + (now - num(bridge, clock)) * rate).min(rate);
    bridge.set(clock, &now.to_variant());
    bridge.set(held, &count.to_variant());
    count >= 1.0
}

fn spent(bridge: &mut Obj, held: &str) {
    let raised = (num(bridge, held) - 1.0).to_variant();
    bridge.set(held, &raised);
}

fn others(bridge: &mut Obj, except: i64, kind: i64, body: &PackedByteArray) {
    let Ok(peers) = bridge.get("_ready_peers").try_to::<AnyDictionary>() else {
        return;
    };
    for id in peers.keys_array().iter_shared() {
        let peer = real(&id) as i64;
        if peer != except {
            tell(bridge, peer, kind, body);
        }
    }
}

pub(super) fn hand(bridge: &mut Obj, id: i64, code: i64, point: Vector3, except: i64) {
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_bits(code, 3);
    w.write_vec3_range([point.x, point.y, point.z], -1024.0, 1024.0, 24);
    others(bridge, except, 61, &PackedByteArray::from(w.bytes));
}

fn splat(bridge: &mut Obj, point: Vector3, from: Vector3, except: i64) -> bool {
    let Some(game) = obj(bridge, "game") else {
        return false;
    };
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return false;
    }
    let Ok(peers) = bridge.get("_ready_peers").try_to::<AnyDictionary>() else {
        return false;
    };
    if peers.len() <= usize::from(peers.contains_key(except)) {
        return false;
    }
    if !budget(bridge, "_splat_at", "_splat_budget", 24.0) {
        return false;
    }
    let along = point - from;
    if along.length() < 0.01 {
        return false;
    }
    let Some(mut space) = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state())
    else {
        return false;
    };
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(point);
    ray.set_to(point + along.normalized() * 4.0);
    ray.set_collision_mask(crate::zz_asks::world_mask(&game) as u32);
    let hit = space.intersect_ray(&ray);
    if hit.is_empty() {
        return false;
    }
    let Some(codec) = codec(bridge) else {
        return false;
    };
    let (Some(point), Some(normal)) = (hit.get("position"), hit.get("normal")) else {
        return false;
    };
    spent(bridge, "_splat_budget");
    let body = codec.bind().write_splat(point.to(), normal.to());
    others(bridge, except, 42, &body);
    true
}

pub(super) fn cue(bridge: &mut Obj, id: StringName, code: i64) {
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let Some(mut who) = crate::zz_asks::player(&game, &id.to_variant()) else {
        return;
    };
    if code == 4 {
        #[cfg(feature = "survivors")]
        if !crate::zz_survivor::is_up(&who) {
            return;
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        if who.has_meta("zz_grunted") && now - (real(&who.get_meta("zz_grunted")) as i64) < 900 {
            return;
        }
        who.set_meta("zz_grunted", &now.to_variant());
    }
    let id = session(&id);
    let except = if code == 4 { peer(bridge, id) } else { 0 };
    hand(bridge, id, code, Vector3::ZERO, except);
}

fn map_fx(mut bridge: Obj, body: PackedByteArray) {
    if HOOKS.own(&bridge) & 8 != 0 {
        bridge.call("_map_fx", &[body.to_variant()]);
        return;
    }
    if budget(&mut bridge, "_map_fx_at", "_map_fx_budget", 16.0) {
        spent(&mut bridge, "_map_fx_budget");
        broadcast(bridge, 47, body);
    }
}

fn sound(bridge: &mut Obj, kind: i64, entity: i64, flag: bool, seconds: f64, from: f64, to: f64) {
    if to >= 0.0 {
        let key = entity.max(0) * 4 + kind;
        bridge
            .get("_sound_last")
            .call("set", &[key.to_variant(), varray![flag, to].to_variant()]);
    }
    let mut w = Writer::new();
    w.write_bits(kind, 2);
    w.write_varint(entity.max(0));
    w.write_bits(i64::from(flag), 1);
    w.write_varint(if !seconds.is_finite() || seconds <= 0.0 {
        0
    } else {
        (seconds * 10.0).round() as i64
    });
    for v in [from, to] {
        let value = if v < 0.0 {
            0
        } else if kind == 0 {
            (v.clamp(0.0, 1.0) * 200.0).round() as i64 + 1
        } else {
            v.clamp(1.0, 255.0).round() as i64 + 1
        };
        w.write_bits(value, 9);
    }
    map_fx(bridge.clone(), PackedByteArray::from(w.bytes));
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn _on_downed(this: Gd<Self>, id: StringName, by: StringName, why: StringName) {
        let mut w = Writer::new();
        let killer = by.to_string();
        let player = killer.starts_with("u");
        w.write_varint(session(&id));
        w.write_varint(if player { session(&by) } else { 0 });
        write_text(&mut w, &why.to_string(), 64);
        write_text(&mut w, if player { "" } else { &killer }, 64);
        write_text(&mut w, "", 64);
        broadcast(this.upcast(), 15, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_revived(this: Gd<Self>, id: StringName, by: StringName) {
        broadcast(this.upcast(), 16, pair(&id, &by));
    }

    #[func(gd_self)]
    fn _on_defibbed(this: Gd<Self>, id: StringName, by: StringName) {
        broadcast(this.upcast(), 43, pair(&id, &by));
    }

    #[func(gd_self)]
    fn _on_rescued(this: Gd<Self>, id: StringName) {
        broadcast(this.upcast(), 17, number(session(&id)));
    }

    #[func(gd_self)]
    fn _on_biled(this: Gd<Self>, id: StringName, seconds: f64) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        w.write_float_range(seconds.clamp(0.0, 120.0), 0.0, 120.0, 12);
        broadcast(this.upcast(), 28, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_hurt(this: Gd<Self>, id: StringName, amount: f64, from: Vector3) {
        let mut bridge = this.upcast::<Object>();
        let to = peer(&bridge, session(&id));
        cue(&mut bridge, id, 4);
        if to > 0
            && let Some(codec) = codec(&bridge)
        {
            tell(&mut bridge, to, 32, &codec.bind().write_hurt(amount, from));
        }
    }

    #[func(gd_self)]
    fn _on_ammo(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast::<Object>();
        let id = session(&id);
        let to = peer(&bridge, id);
        tell(&mut bridge, to, 33, &number(id));
    }

    #[func(gd_self)]
    fn _on_hit_landed(
        this: Gd<Self>,
        id: StringName,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) {
        let mut bridge = this.upcast::<Object>();
        let session = session(&id);
        let to = peer(&bridge, session);
        if to > 0
            && let Some(codec) = codec(&bridge)
        {
            tell(
                &mut bridge,
                to,
                34,
                &codec
                    .bind()
                    .write_hit(victim, amount, point, killed, headshot),
            );
        }
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let Some(mut who) = crate::zz_asks::player(&game, &id.to_variant()) else {
            return;
        };
        #[cfg(feature = "survivors")]
        let eye = crate::zz_survivor::stand(&who)
            .map(|(_, eye)| eye)
            .unwrap_or_default();
        #[cfg(not(feature = "survivors"))]
        let eye = who.call("eye_position", &[]).try_to().unwrap_or_default();
        if HOOKS.own(&bridge) & 4 != 0 {
            bridge.call(
                "splat",
                &[point.to_variant(), eye.to_variant(), to.to_variant()],
            );
        } else {
            splat(&mut bridge, point, eye, to);
        }
        let Some(mut sounds) = obj(&bridge, "_weapon_sounds") else {
            return;
        };
        let held = crate::port_game_zombie_zone::held_id(&mut who);
        if !crate::port_game_zombie_zone::is_melee(&mut sounds, &held) {
            return;
        }
        let tick = int(&game, "_tick");
        let rate = int(&game, "tick_rate");
        let last = if who.has_meta("zz_hit_heard") {
            real(&who.get_meta("zz_hit_heard")) as i64
        } else {
            -rate
        };
        if tick - last <= (rate as f64 * 0.1) as i64 {
            return;
        }
        who.set_meta("zz_hit_heard", &tick.to_variant());
        hand(&mut bridge, session, 1, point, to);
    }

    #[func(gd_self)]
    fn _on_objective(this: Gd<Self>, index: i64, state: StringName) {
        let mut w = Writer::new();
        w.write_varint(index.max(0));
        w.write_bits(super::objective_code(&state.to_string()), 2);
        broadcast(this.upcast(), 29, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_gate(this: Gd<Self>, gate: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &gate.to_string(), 64);
        broadcast(this.upcast(), 30, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_support(this: Gd<Self>, index: i64) {
        broadcast(this.upcast(), 51, number(index));
    }

    #[func(gd_self)]
    fn _on_mover(this: Gd<Self>, index: i64) {
        let bridge = this.upcast::<Object>();
        let Some(mut mechanics) = obj(&bridge, "game")
            .and_then(|game| obj(&game, "map"))
            .and_then(|map| obj(&map, "mechanics"))
        else {
            return;
        };
        let Some(codec) = codec(&bridge) else {
            return;
        };
        let Ok(state) = mechanics
            .call("snapshot", &[index.to_variant()])
            .try_to::<AnyArray>()
        else {
            return;
        };
        let body = codec.bind().write_mover(state, index);
        broadcast(bridge, 41, body);
    }

    #[func(gd_self)]
    fn _on_survival(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        let Some(mut game) = obj(&bridge, "game") else {
            return;
        };
        let held = game.call("survival_state", &[]);
        if !super::super::empty(&held) {
            broadcast(bridge, 35, survival_body(&held));
        }
    }

    #[func(gd_self)]
    fn _on_hazard_ended(this: Gd<Self>, id: i64) {
        broadcast(this.upcast(), 24, number(id));
    }

    #[func(gd_self)]
    fn _on_thrown(this: Gd<Self>, id: i64, kind: StringName, from: Vector3, velocity: Vector3) {
        let bridge = this.upcast::<Object>();
        if let Some(codec) = codec(&bridge) {
            broadcast(
                bridge,
                25,
                codec.bind().write_throw(id, kind, from, velocity),
            );
        }
    }

    #[func(gd_self)]
    fn _on_landed(this: Gd<Self>, id: i64, kind: StringName, at: Vector3) {
        let bridge = this.upcast::<Object>();
        if let Some(codec) = codec(&bridge) {
            broadcast(bridge, 26, codec.bind().write_landed(id, kind, at));
        }
    }

    #[func(gd_self)]
    fn _on_bounced(this: Gd<Self>, id: i64, at: Vector3, velocity: Vector3) {
        let bridge = this.upcast::<Object>();
        if let Some(codec) = codec(&bridge) {
            broadcast(bridge, 60, codec.bind().write_bounce(id, at, velocity));
        }
    }

    #[func(gd_self)]
    fn _on_turret_fire(this: Gd<Self>, id: i64, target: Vector3) {
        let bridge = this.upcast::<Object>();
        if let Some(codec) = codec(&bridge) {
            broadcast(bridge, 39, codec.bind().write_turret_fire(id, target));
        }
    }

    #[func(gd_self)]
    fn _on_turret_ended(this: Gd<Self>, id: i64) {
        broadcast(this.upcast(), 40, number(id));
    }

    #[func(gd_self)]
    fn _on_loot_moved(this: Gd<Self>, batch: AnyArray) {
        let bridge = this.upcast::<Object>();
        if let Some(codec) = codec(&bridge) {
            broadcast(bridge, 48, codec.bind().write_loot_moved(batch));
        }
    }

    #[func(gd_self)]
    fn _marks_to_all(this: Gd<Self>, marks: AnyArray) {
        let mut bridge = this.upcast::<Object>();
        if !budget(&mut bridge, "_impact_at", "_impact_budget", 30.0) {
            return;
        }
        spent(&mut bridge, "_impact_budget");
        if let Some(codec) = codec(&bridge) {
            broadcast(bridge, 56, codec.bind().write_impact(marks));
        }
    }

    #[func(gd_self)]
    fn splat(
        this: Gd<Self>,
        point: Vector3,
        from: Vector3,
        #[opt(default = 0)] except_peer: i64,
    ) -> bool {
        splat(&mut this.upcast(), point, from, except_peer)
    }

    #[func(gd_self)]
    fn _map_fx(this: Gd<Self>, body: PackedByteArray) {
        let mut bridge = this.upcast::<Object>();
        if budget(&mut bridge, "_map_fx_at", "_map_fx_budget", 16.0) {
            spent(&mut bridge, "_map_fx_budget");
            broadcast(bridge, 47, body);
        }
    }

    #[func(gd_self)]
    fn _on_fade(this: Gd<Self>, entity: i64, fading_in: bool, seconds: f64, from: f64, to: f64) {
        sound(&mut this.upcast(), 0, entity, fading_in, seconds, from, to);
    }

    #[func(gd_self)]
    fn _on_spin(this: Gd<Self>, entity: i64, seconds: f64, from: f64, to: f64) {
        sound(&mut this.upcast(), 1, entity, true, seconds, from, to);
    }

    #[func(gd_self)]
    fn _on_beat(this: Gd<Self>, beat: i64, downbeat: bool) {
        let mut w = Writer::new();
        w.write_bits(2, 2);
        w.write_varint(0);
        w.write_bits(i64::from(downbeat), 1);
        w.write_varint(0);
        w.write_bits(beat.clamp(0, 255) + 1, 9);
        w.write_bits(0, 9);
        map_fx(this.upcast(), PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_shoved(this: Gd<Self>, id: StringName) {
        cue(&mut this.upcast(), id, 5);
    }

    #[func(gd_self)]
    fn _on_healed(this: Gd<Self>, id: StringName, _by: StringName, _amount: f64) {
        let mut bridge = this.upcast::<Object>();
        let to = peer(&bridge, session(&id));
        tell(&mut bridge, to, 33, &number(0));
    }

    #[func(gd_self)]
    fn _on_dry(
        this: Gd<Self>,
        _slot: i64,
        _bridge: Obj,
        player_id: StringName,
        mut last: Array<i64>,
    ) {
        let mut bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let tick = int(&game, "_tick");
        let fresh = tick - last.at(0) > int(&game, "tick_rate") / 4;
        last.set(0, tick);
        if fresh {
            let id = session(&player_id);
            let own = peer(&bridge, id);
            hand(&mut bridge, id, 0, Vector3::ZERO, own);
        }
    }

    #[func(gd_self)]
    fn _on_dry_hand(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast::<Object>();
        let id = session(&id);
        let own = peer(&bridge, id);
        hand(&mut bridge, id, 0, Vector3::ZERO, own);
    }

    #[func(gd_self)]
    fn _on_grenade_armed(this: Gd<Self>, id: StringName, on: bool) {
        hand(
            &mut this.upcast(),
            session(&id),
            if on { 2 } else { 3 },
            Vector3::ZERO,
            0,
        );
    }

    #[func(gd_self)]
    fn _on_notice(this: Gd<Self>, text: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        broadcast(this.upcast(), 10, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_told(this: Gd<Self>, id: StringName, text: GString) {
        let mut bridge = this.upcast::<Object>();
        let to = peer(&bridge, session(&id));
        if to <= 0 {
            return;
        }
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        tell(&mut bridge, to, 10, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn notice(this: Gd<Self>, peer_id: i64, text: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        tell(
            &mut this.upcast(),
            peer_id,
            10,
            &PackedByteArray::from(w.bytes),
        );
    }
}
