//! Player, zombie, knife and text event bodies on the Zombie Zone link.
use super::items::{name, point, text, write_point};
use super::signals::{broadcast, peer, session, tell};
use super::{GSSimZzNetworkNode, Obj, at, int, num, obj, real};
use crate::net_bits::stream::write_text;
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

fn key(id: i64) -> Variant {
    StringName::from(format!("u{id}").as_str()).to_variant()
}

fn player(game: &Obj, id: i64) -> Option<Obj> {
    crate::zz_asks::player(game, &key(id))
}

fn write_death(w: &mut Writer, death: &Obj) {
    write_text(w, &death.get("reaction").stringify().to_string(), 24);
    w.write_varint(int(death, "roll_seed"));
    w.write_varint((num(death, "damage").round() as i64).clamp(0, 10000));
    let dir = death
        .get("direction")
        .try_to::<Vector3>()
        .unwrap_or_default();
    let has_dir = dir.length_squared() > 0.0001;
    w.write_bits(i64::from(has_dir), 1);
    if has_dir {
        w.write_direction([dir.x, dir.y, dir.z], 10);
    }
    w.write_bits(i64::from(death.get("headshot").booleanize()), 1);
}

fn read_death(bridge: &Obj, r: &mut Reader) -> Variant {
    let reaction = text(r, 24);
    let seed = r.read_varint();
    let damage = r.read_varint() as f64;
    let dir = if r.read_bits(1) != 0 {
        let [x, y, z] = r.read_direction(10);
        Vector3::new(x, y, z)
    } else {
        Vector3::ZERO
    };
    let headshot = r.read_bits(1) != 0;
    let Some(mut factory) = obj(bridge, "Death") else {
        return Variant::nil();
    };
    let Ok(mut death) = factory.call("new", &[]).try_to::<Obj>() else {
        return Variant::nil();
    };
    if !reaction.is_empty() {
        death.set("reaction", &StringName::from(&reaction).to_variant());
    }
    death.set("roll_seed", &seed.to_variant());
    death.set("damage", &damage.to_variant());
    death.set("direction", &dir.to_variant());
    death.set("headshot", &headshot.to_variant());
    death.to_variant()
}

fn chat(bridge: &Obj, r: &mut Reader) -> VarDictionary {
    let mut wire = VarDictionary::new();
    wire.set("n", r.read_varint());
    wire.set("t", r.read_bits(32));
    wire.set("c", text(r, 24));
    let kind = r.read_bits(4);
    let names = bridge.get("CHAT_KINDS");
    let value = if kind < crate::net_glue::len(&names) {
        names.call("get", &[kind.to_variant()])
    } else {
        "say".to_variant()
    };
    wire.set("k", value);
    for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
        wire.set(field, text(r, limit));
    }
    let player = r.read_varint();
    if player > 0 {
        let mut meta = VarDictionary::new();
        meta.set("p", player);
        wire.set("x", meta);
    }
    wire.set("ok", !r.exhausted);
    wire
}

fn effects(r: &mut Reader) -> VarArray {
    let json = text(r, 2048);
    let mut out = VarArray::new();
    let Ok(rows) = Json::parse_string(&json).try_to::<VarArray>() else {
        return out;
    };
    for raw in rows.iter_shared() {
        let Ok(row) = raw.try_to::<VarArray>() else {
            continue;
        };
        if row.len() < 5 {
            continue;
        }
        let mut effect = VarDictionary::new();
        effect.set("title", row.at(0).stringify());
        effect.set("stacks", real(&row.at(1)) as i64);
        effect.set("seconds", real(&row.at(2)));
        effect.set("who", row.at(3).stringify());
        effect.set("scale", real(&row.at(4)));
        effect.set("id", row.get(5).map(|v| v.stringify()).unwrap_or_default());
        out.push(&effect.to_variant());
    }
    out
}

pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) -> bool {
    match kind {
        8 => {
            let id = r.read_varint();
            let by = r.read_varint();
            let why = name(r);
            let by_kind = name(r);
            let weapon = name(r);
            let death = (r.end - r.bit_pos >= 8).then(|| read_death(bridge, r));
            if !r.exhausted {
                if let Some(death) = death
                    && let Some(mut who) = player(game, id)
                {
                    who.set("death", &death);
                }
                bridge.emit_signal(
                    "death_received",
                    &[
                        id.to_variant(),
                        by.to_variant(),
                        why.to_variant(),
                        by_kind.to_variant(),
                        weapon.to_variant(),
                    ],
                );
            }
        }
        11 => {
            let wire = chat(bridge, r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", &[wire.to_variant()]);
            }
        }
        12 => {
            let viewer = r.read_varint();
            let mode = r.read_bits(3);
            let target = r.read_varint();
            let killer = r.read_varint();
            let death_at = point(r);
            if !r.exhausted
                && let Some(mut spectate) = obj(game, "spectate")
            {
                let optional = |id| {
                    if id == 0 {
                        StringName::new().to_variant()
                    } else {
                        key(id)
                    }
                };
                spectate.call(
                    "apply_view",
                    &[
                        key(viewer),
                        mode.to_variant(),
                        optional(target),
                        optional(killer),
                        death_at.to_variant(),
                    ],
                );
                bridge.emit_signal(
                    "spectate_received",
                    &[viewer.to_variant(), mode.to_variant(), target.to_variant()],
                );
            }
        }
        13 => {
            let mut info = VarDictionary::new();
            info.set("net_id", r.read_varint());
            info.set("kind", name(r));
            info.set("variant", r.read_bits(16));
            info.set("at", point(r));
            info.set("ok", !r.exhausted);
            if !r.exhausted {
                bridge.call("_mirror_zombie", &[info.to_variant()]);
            }
        }
        14 => {
            let id = r.read_varint();
            let killed = r.read_bits(1) != 0;
            let death = if r.bit_pos < r.end && r.read_bits(1) != 0 {
                read_death(bridge, r)
            } else {
                Variant::nil()
            };
            if !r.exhausted {
                bridge.call(
                    "_drop_zombie_mirror",
                    &[id.to_variant(), killed.to_variant(), death],
                );
            }
        }
        31 => {
            let rows = effects(r);
            if !r.exhausted {
                bridge.emit_signal("effects_received", &[rows.to_variant()]);
            }
        }
        44 | 49 => {
            let shop = kind == 44;
            let json = text(r, if shop { 32768 } else { 2048 });
            if !r.exhausted {
                bridge.emit_signal(
                    if shop {
                        "shop_received"
                    } else {
                        "carry_received"
                    },
                    &[json.to_variant()],
                );
            }
        }
        52 => {
            let id = r.read_varint();
            let class = name(r);
            let skin = name(r);
            if !r.exhausted
                && let Some(who) = player(game, id)
                && let Some(mut classes) = obj(bridge, "ZzClasses")
            {
                let def = classes.call("def_of", &[GString::from(&class).to_variant()]);
                game.call(
                    "set_class",
                    &[who.to_variant(), class.to_variant(), skin.to_variant(), def],
                );
            }
        }
        57 => {
            let id = r.read_varint();
            let owner = r.read_varint();
            let phase = r.read_bits(2);
            let victim = r.read_varint();
            let [x, y, z] = r.read_vec3_range(-4096., 4096., 20);
            let [dx, dy, dz] = r.read_vec3_range(-64., 64., 12);
            if r.read_bits(1) != 0 && r.read_float32() > 0.0 {
                r.read_direction(16);
            }
            if !r.exhausted
                && let Some(mut knives) =
                    obj(game, "weapon_layer").and_then(|layer| obj(&layer, "knives"))
            {
                knives.call(
                    "mirror",
                    &[
                        id.to_variant(),
                        owner.to_variant(),
                        phase.to_variant(),
                        victim.to_variant(),
                        Vector3::new(x, y, z).to_variant(),
                        Vector3::new(dx, dy, dz).to_variant(),
                    ],
                );
            }
        }
        59 => {
            let id = name(r);
            let code = r.read_varint();
            if !r.exhausted && code >= 0 {
                bridge.emit_signal("fitting_received", &[id.to_variant(), code.to_variant()]);
            }
        }
        63 => {
            if let Some(native) =
                obj(game, "ballistics").and_then(|ballistics| obj(&ballistics, "native"))
                && let Ok(ballistics) = native.try_cast::<crate::zz_ballistics::GSSimZzBallistics>()
            {
                ballistics
                    .bind()
                    .hear_world(PackedByteArray::from(r.bytes), 1024.0);
            }
        }
        _ => return false,
    }
    true
}

fn json(object: &mut Obj, args: &[Variant], limit: usize) -> PackedByteArray {
    let text = object.call("state_json", args).stringify().to_string();
    let bytes = text.as_bytes();
    let mut w = Writer::new();
    w.write_bytes(&bytes[..bytes.len().min(limit)]);
    PackedByteArray::from(w.bytes)
}

fn create(bridge: &Obj, name: &str) -> Option<Obj> {
    obj(bridge, name)?.call("new", &[]).try_to().ok()
}

fn add(parent: &mut Obj, child: &mut Obj, name: &str) {
    child.set("name", &name.to_variant());
    parent.call("add_child", &[child.to_variant()]);
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn _unregister(this: Gd<Self>, net_id: i64) {
        let bridge = this.upcast::<Object>();
        let Some(mut registry) = obj(&bridge, "net").and_then(|net| obj(&net, "registry")) else {
            return;
        };
        static REGISTRY: crate::stock::Stock =
            crate::stock::Stock::new("gs_net_registry.gd", &["unregister"]);
        if REGISTRY.extends(&registry) && REGISTRY.own(&registry) == 0 {
            crate::gs_net::registry::unregister(&mut registry, net_id);
        } else {
            registry.call("unregister", &[net_id.to_variant()]);
        }
        if super::flag(&bridge, "_in_server_tick") {
            bridge
                .get("_unregistered_in_tick")
                .call("append", &[net_id.to_variant()]);
        }
    }

    #[func(gd_self)]
    fn _on_zombie_died(this: Gd<Self>, npc: Obj, _by: StringName) {
        this.upcast::<Object>()
            .get("_died")
            .call("set", &[npc.get("instance_id"), true.to_variant()]);
    }

    #[func(gd_self)]
    fn _on_zombie_spawned(this: Gd<Self>, npc: Obj) {
        let bridge = this.upcast::<Object>();
        let nets = bridge.get("_zombie_nets");
        let instance = npc.get("instance_id");
        if nets
            .call("has", std::slice::from_ref(&instance))
            .booleanize()
        {
            return;
        }
        let (Some(mut body), Some(net), Some(def), Some(mut behaviour), Some(mut identity)) = (
            obj(&npc, "node"),
            obj(&bridge, "net"),
            obj(&npc, "def"),
            create(&bridge, "ZzNpcNet"),
            create(&bridge, "Identity"),
        ) else {
            return;
        };
        let kind = def.get("id").stringify().to_string();
        behaviour.set("npc", &npc.to_variant());
        behaviour.set("body", &body.to_variant());
        add(&mut body, &mut behaviour, "Net");
        identity.set("owner_peer_id", &0i64.to_variant());
        identity.set("authority", &0i64.to_variant());
        identity.set("always_relevant", &(kind == "brute").to_variant());
        let tag = if kind.is_empty() || kind == "common" {
            "common"
        } else {
            "special"
        };
        let mut tags = PackedStringArray::new();
        tags.push(GString::from(tag));
        identity.set("interest_tags", &tags.to_variant());
        identity.set("interest_linger_sec", &3.0.to_variant());
        add(&mut body, &mut identity, "Identity");
        let (Some(mut registry), Some(clock)) = (obj(&net, "registry"), obj(&net, "clock")) else {
            return;
        };
        let result = registry.call(
            "register",
            &[
                identity.to_variant(),
                0i64.to_variant(),
                clock.get("tick"),
                net.get("config"),
            ],
        );
        if !crate::net_glue::prop(&result, "ok").booleanize() {
            godot_warn!(
                "Could not replicate a zombie: {}",
                crate::net_glue::prop(&result, "error")
            );
            return;
        }
        nets.call("set", &[instance, behaviour.to_variant()]);
        if !crate::body_mirror::pull_one(&mut behaviour) {
            behaviour.call("pull", &[]);
        }
        let mut w = Writer::new();
        w.write_varint(int(&identity, "net_id"));
        write_text(&mut w, &kind, 64);
        w.write_bits(int(&body, "variant") & 0xffff, 16);
        let pos = if super::flag(&npc, "alive") {
            body.get("global_position").try_to().unwrap_or_default()
        } else {
            Vector3::ZERO
        };
        write_point(&mut w, pos);
        broadcast(bridge, 13, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_zombie_removed(this: Gd<Self>, npc: Obj, _reason: StringName) {
        let bridge = this.clone().upcast::<Object>();
        let instance = npc.get("instance_id");
        let nets = bridge.get("_zombie_nets");
        let died = bridge.get("_died");
        let behaviour = at(&nets, &instance).and_then(|v| v.try_to::<Obj>().ok());
        nets.call("erase", std::slice::from_ref(&instance));
        let killed = at(&died, &instance).is_some_and(|v| v.booleanize());
        died.call("erase", &[instance]);
        let Some(identity) = behaviour.and_then(|behaviour| obj(&behaviour, "identity")) else {
            return;
        };
        if obj(&bridge, "net").is_none() {
            return;
        }
        let id = int(&identity, "net_id");
        Self::_unregister(this, id);
        let death = killed
            .then(|| obj(&npc, "node").and_then(|body| obj(&body, "death")))
            .flatten();
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_bits(i64::from(killed), 1);
        w.write_bits(i64::from(death.is_some()), 1);
        if let Some(death) = death {
            write_death(&mut w, &death);
        }
        broadcast(bridge, 14, PackedByteArray::from(w.bytes));
    }
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn _on_player_died(this: Gd<Self>, player_id: StringName, by: StringName, why: StringName) {
        let bridge = this.upcast::<Object>();
        let who = obj(&bridge, "game").and_then(|game| player(&game, session(&player_id)));
        let by_player = by.to_string().starts_with('u');
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        w.write_varint(if by_player { session(&by) } else { 0 });
        write_text(&mut w, &why.to_string(), 64);
        write_text(
            &mut w,
            &if by_player {
                String::new()
            } else {
                by.to_string()
            },
            64,
        );
        let weapon = who
            .as_ref()
            .map(|who| who.get("death_weapon").stringify().to_string())
            .unwrap_or_default();
        write_text(&mut w, &weapon, 64);
        if let Some(death) = who.and_then(|who| obj(&who, "death")) {
            write_death(&mut w, &death);
        }
        broadcast(bridge, 8, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_spectate_changed(this: Gd<Self>, key: GString) {
        let mut bridge = this.upcast::<Object>();
        let id = session(&StringName::from(&key));
        let peer_id = peer(&bridge, id);
        if peer_id <= 0 || super::ready(&bridge, peer_id) != Some(true) {
            return;
        }
        let Some(mut manager) = obj(&bridge, "game")
            .and_then(|game| obj(&game, "spectate"))
            .and_then(|spectate| obj(&spectate, "manager"))
        else {
            return;
        };
        let Ok(view) = manager.call("view", &[key.to_variant()]).try_to::<Obj>() else {
            return;
        };
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_bits(int(&view, "mode").clamp(0, 7), 3);
        for field in ["target", "killer"] {
            w.write_varint(session(&StringName::from(&view.get(field).stringify())).max(0));
        }
        write_point(
            &mut w,
            view.get("death_position").try_to().unwrap_or_default(),
        );
        tell(&mut bridge, peer_id, 12, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn announce_classed(
        this: Gd<Self>,
        player_id: StringName,
        class_id: StringName,
        skin: StringName,
    ) {
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        write_text(&mut w, &class_id.to_string(), 64);
        write_text(&mut w, &skin.to_string(), 64);
        broadcast(this.upcast(), 52, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_carry_changed(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast::<Object>();
        let player_id = session(&id);
        let peer_id = peer(&bridge, player_id);
        if peer_id > 0
            && let Some(game) = obj(&bridge, "game")
            && let Some(who) = player(&game, player_id)
            && let Some(mut carry) = obj(&game, "carry")
        {
            tell(
                &mut bridge,
                peer_id,
                49,
                &json(&mut carry, &[who.to_variant()], 2048),
            );
        }
    }

    #[func(gd_self)]
    fn _on_shop_changed(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        if let Some(mut shop) = obj(&bridge, "game").and_then(|game| obj(&game, "shop")) {
            broadcast(bridge, 44, json(&mut shop, &[], 32768));
        }
    }

    #[func(gd_self)]
    fn _on_knife(
        this: Gd<Self>,
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
    ) {
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_varint(owner.max(0));
        w.write_bits(phase.clamp(0, 3), 2);
        w.write_varint(victim.max(0));
        w.write_vec3_range([at.x, at.y, at.z], -4096., 4096., 20);
        w.write_vec3_range([motion.x, motion.y, motion.z], -64., 64., 12);
        w.write_bits(0, 1);
        broadcast(this.upcast(), 57, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_effects_changed(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        let Some(mut boxes) = obj(&bridge, "game").and_then(|game| obj(&game, "boxes")) else {
            return;
        };
        let Ok(summary) = boxes.call("effects_summary", &[]).try_to::<VarArray>() else {
            return;
        };
        let mut rows = VarArray::new();
        for effect in summary.iter_shared() {
            let field = |name: &str| at(&effect, &name.to_variant()).unwrap_or_default();
            let mut row = VarArray::new();
            row.push(&field("title").stringify().to_variant());
            row.push(&(real(&field("stacks")) as i64).to_variant());
            row.push(&((real(&field("seconds")) * 10.0).round() / 10.0).to_variant());
            row.push(&field("who").stringify().to_variant());
            row.push(&((real(&field("scale")) * 100.0).round() / 100.0).to_variant());
            row.push(
                &at(&effect, &"id".to_variant())
                    .map(|v| v.stringify())
                    .unwrap_or_default()
                    .to_variant(),
            );
            rows.push(&row.to_variant());
        }
        let mut w = Writer::new();
        write_text(
            &mut w,
            &Json::stringify(&rows.to_variant()).to_string(),
            2048,
        );
        broadcast(bridge, 31, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let mut bridge = this.upcast::<Object>();
        let field = |name: &str| wire.get(name).unwrap_or_default();
        let mut w = Writer::new();
        w.write_varint(real(&field("n")) as i64);
        w.write_bits(real(&field("t")) as i64, 32);
        write_text(
            &mut w,
            &wire
                .get("c")
                .map(|v| v.stringify())
                .unwrap_or_default()
                .to_string(),
            24,
        );
        let names = bridge.get("CHAT_KINDS");
        let kind = wire
            .get("k")
            .map(|v| v.stringify())
            .unwrap_or_else(|| GString::from("say"));
        w.write_bits(
            real(&names.call("find", &[kind.to_variant()])).max(0.) as i64,
            4,
        );
        for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
            write_text(
                &mut w,
                &wire
                    .get(field)
                    .map(|v| v.stringify())
                    .unwrap_or_default()
                    .to_string(),
                limit,
            );
        }
        let id = at(&field("x"), &"p".to_variant()).map_or(0, |v| real(&v) as i64);
        w.write_varint(id.max(0));
        tell(&mut bridge, peer_id, 11, &PackedByteArray::from(w.bytes));
    }
}
