//! Playlot's bodies (`PlaylotPropNet`): the pose, whether it is frozen, its size and paint, and up to three ropes.
//! An armed NPC (`PlaylotNpcNet`) says the weapon in its hands as well.

use godot::builtin::{VarArray, VarDictionary};
use godot::classes::RigidBody3D;
use godot::prelude::*;

use super::draw::turned;
use crate::names::{held, names, read, read_array, write};
use crate::rope_view::GSSimRopeView;
use crate::stock::Stock;
static NPC: Stock = Stock::new("playlot_npc_net.gd", &["_on_weapon_state", "_show_weapon"]);

names!(Keys {
    prop,
    identity,
    is_authoritative,
    net_position,
    net_rotation,
    net_frozen,
    net_scale,
    net_tint,
    size_scale,
    tint,
    ropes,
    peer,
    a,
    b,
    length,
    net_id_of,
    mirror_of,
    tick_seconds_fn,
    baseline = "_baseline",
    sent_tick = "_sent_tick",
    sent_position = "_sent_position",
    mirror_velocity,
    applied_scale = "_applied_scale",
    applied_tint = "_applied_tint",
    set_size_scale,
    set_tint,
    rope_views = "_rope_views",
    weapon_id,
    zee_rig,
    arsenal,
    fire_seq,
    fire_kind,
    reloading = "_reloading",
    switch_done_tick = "_switch_done_tick",
    net_weapon,
    net_fire_seq,
    net_fire_kind,
    net_reloading,
    net_switching,
    shown_weapon = "_shown_weapon",
    shown_busy = "_shown_busy",
    seen_fire_seq = "_seen_fire_seq",
    show_weapon_state = "_on_weapon_state",
});

fn asked(obj: &Gd<Object>, name: &StringName) -> Option<Callable> {
    obj.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// One rope's four fields.
struct Slot {
    peer: StringName,
    a: StringName,
    b: StringName,
    length: StringName,
}

struct Names {
    k: Keys,
    slots: [Slot; 3],
}

impl Default for Names {
    fn default() -> Self {
        Self {
            k: Keys::default(),
            slots: ["net_rope", "net_rope1", "net_rope2"].map(|at| Slot {
                peer: format!("{at}_peer").as_str().into(),
                a: format!("{at}_a").as_str().into(),
                b: format!("{at}_b").as_str().into(),
                length: format!("{at}_length").as_str().into(),
            }),
        }
    }
}

thread_local! {
    static NAMES: Names = Names::default();
}

/// No rope in this slot.
const NONE: i64 = -1;
/// The far end is a point of the world.
const WORLD: i64 = 0;
/// `ZeeWeaponNet.FIRE_SEQ_WRAP`.
const FIRE_SEQ_WRAP: i64 = 16;

#[allow(clippy::cast_precision_loss)] // a size is small
pub(super) fn pull(net: &mut Gd<Object>) {
    NAMES.with(|n| {
        let k = &n.k;
        let Some(prop) = held::<Node3D>(net, &k.prop).filter(|p| p.is_inside_tree()) else {
            return;
        };
        let at = prop.get_global_transform();
        write(net, &k.net_position, at.origin);
        write(
            net,
            &k.net_rotation,
            at.basis.orthonormalized().get_quaternion(),
        );
        if let Ok(body) = prop.clone().try_cast::<RigidBody3D>() {
            write(net, &k.net_frozen, body.is_freeze_enabled());
        }
        let size = prop.get(&k.size_scale);
        let size = size
            .try_to::<f64>()
            .or_else(|_| size.try_to::<i64>().map(|whole| whole as f64))
            .unwrap_or(1.0);
        write(net, &k.net_scale, size);
        let paint = prop
            .get(&k.tint)
            .try_to::<Color>()
            .ok()
            .filter(|c| c.a > 0.0)
            .map_or(0, packed);
        write(net, &k.net_tint, paint);
        pull_ropes(n, &prop, net);
    });
}

/// `Color.to_rgba32`.
fn packed(c: Color) -> i64 {
    [c.r8(), c.g8(), c.b8(), c.a8()]
        .into_iter()
        .fold(0, |all, part| all << 8 | i64::from(part))
}

fn unpacked(paint: i64) -> Color {
    let part = |shift: u32| u8::try_from(paint >> shift & 0xff).unwrap_or(0);
    if paint == 0 {
        Color::from_rgba(0.0, 0.0, 0.0, 0.0)
    } else {
        Color::from_rgba8(part(24), part(16), part(8), part(0))
    }
}

fn pull_ropes(n: &Names, prop: &Gd<Node3D>, net: &mut Gd<Object>) {
    let k = &n.k;
    let ropes = read_array(prop, &k.ropes);
    for (i, slot) in n.slots.iter().enumerate() {
        let rope = ropes.get(i).and_then(|r| r.try_to::<VarDictionary>().ok());
        let Some(rope) = rope else {
            if read::<i64>(net, &slot.peer) != NONE {
                write(net, &slot.peer, NONE);
            }
            continue;
        };
        let value = |key: &StringName| rope.get(key).unwrap_or_default();
        let peer = value(&k.peer)
            .try_to::<Option<Gd<Node>>>()
            .ok()
            .flatten()
            .filter(|p| p.is_instance_valid());
        let find = asked(net, &k.net_id_of);
        let id = match (peer, find) {
            (Some(peer), Some(find)) => find.call(&[peer.to_variant()]).try_to().unwrap_or(WORLD),
            _ => WORLD,
        };
        write(net, &slot.peer, id);
        net.set(&slot.a, &value(&k.a));
        net.set(&slot.b, &value(&k.b));
        net.set(&slot.length, &value(&k.length));
    }
}

/// How fast a client's copy moves, between the last two states sent: a player stood on it is carried by this.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub(super) fn arrived(net: &mut Gd<Object>, tick: i64) {
    NAMES.with(|n| {
        let k = &n.k;
        let Some(mut prop) = held::<Node3D>(net, &k.prop) else {
            return;
        };
        if authoritative(k, net) {
            return;
        }
        let Some(at) = read::<VarDictionary>(net, &k.baseline)
            .get(&k.net_position)
            .and_then(|v| v.try_to::<Vector3>().ok())
        else {
            return;
        };
        let last = read::<i64>(net, &k.sent_tick);
        if last >= 0 && tick > last {
            let seconds = asked(net, &k.tick_seconds_fn)
                .and_then(|f| {
                    #[cfg(all(feature = "playlot", feature = "net_bits"))]
                    if f.method_name().is_some_and(|name| name == "_tick_seconds")
                        && let Some(bridge) = f.object()
                        && crate::gs_net::playlot::BRIDGE.extends(&bridge)
                    {
                        return crate::game_frame::obj(&bridge, "net")
                            .and_then(|net| crate::game_frame::obj(&net, "clock"))
                            .map(|clock| crate::net_clock_frame::tick_duration(&clock));
                    }
                    f.call(&[]).try_to_relaxed::<f64>().ok()
                })
                .unwrap_or(0.0);
            if seconds > 0.0 {
                let from = read::<Vector3>(net, &k.sent_position);
                let speed = (at - from) / ((tick - last) as f64 * seconds) as f32;
                prop.set_meta(&k.mirror_velocity, &speed.to_variant());
            }
        }
        write(net, &k.sent_tick, tick);
        write(net, &k.sent_position, at);
    });
}

fn authoritative(k: &Keys, net: &Gd<Object>) -> bool {
    held::<Object>(net, &k.identity).is_some_and(|i| read::<bool>(&i, &k.is_authoritative))
}

pub(super) fn draw(net: &mut Gd<Object>) {
    NAMES.with(|n| {
        let k = &n.k;
        let Some(mut prop) = held::<Node3D>(net, &k.prop).filter(|p| p.is_inside_tree()) else {
            return;
        };
        if authoritative(k, net) {
            return;
        }
        prop.set_global_transform(Transform3D::new(
            turned(read(net, &k.net_rotation)),
            read(net, &k.net_position),
        ));
        if let Ok(mut body) = prop.clone().try_cast::<RigidBody3D>()
            && !body.is_freeze_enabled()
        {
            body.set_freeze_enabled(true);
        }
        let size = read::<f64>(net, &k.net_scale);
        if (size - read::<f64>(net, &k.applied_scale)).abs() > 0.000_01
            && prop.has_method(&k.set_size_scale)
        {
            let now = prop.call(&k.set_size_scale, &[size.to_variant()]);
            net.set(&k.applied_scale, &now);
        }
        let paint = read::<i64>(net, &k.net_tint);
        if paint != read::<i64>(net, &k.applied_tint) && prop.has_method(&k.set_tint) {
            write(net, &k.applied_tint, paint);
            prop.call(&k.set_tint, &[unpacked(paint).to_variant()]);
        }
        draw_ropes(n, &prop, net, None);
    });
}

/// Makes, moves and removes the rope views. Only a rope that changed is touched: a view follows its ends itself.
/// `came`: a mirror just built, whose ropes were waiting for it.
fn draw_ropes(n: &Names, prop: &Gd<Node3D>, net: &Gd<Object>, came: Option<i64>) {
    let k = &n.k;
    let mut views = read::<VarArray>(net, &k.rope_views);
    for (i, slot) in n.slots.iter().enumerate() {
        let Some(view) = views.get(i) else {
            return;
        };
        let view = view
            .try_to::<Option<Gd<GSSimRopeView>>>()
            .ok()
            .flatten()
            .filter(|v| v.is_instance_valid());
        let peer = read::<i64>(net, &slot.peer);
        if peer < 0 {
            if let Some(mut view) = view {
                view.queue_free();
                views.set(i, &Variant::nil());
            }
            continue;
        }
        let told = (
            peer,
            read::<Vector3>(net, &slot.a),
            read::<Vector3>(net, &slot.b),
            read::<f64>(net, &slot.length),
        );
        if came != Some(peer) && view.as_ref().is_some_and(|v| v.bind().told == Some(told)) {
            continue;
        }
        let mut view = view.unwrap_or_else(|| {
            let mut made = GSSimRopeView::new_alloc();
            made.set_name("Rope");
            prop.clone().add_child(&made);
            views.set(i, &made.to_variant());
            made
        });
        let (_, near, far, length) = told;
        if peer == WORLD {
            let mut view = view.bind_mut();
            view.hang(prop.clone(), near, far, length);
            view.told = Some(told);
            continue;
        }
        let find = asked(net, &k.mirror_of);
        let known = find.is_some();
        let node = find.and_then(|f| {
            f.call(&[peer.to_variant()])
                .try_to::<Option<Gd<Node3D>>>()
                .ok()
                .flatten()
        });
        let mut view = view.bind_mut();
        view.follow(prop.clone(), near, node, far, length);
        view.told = known.then_some(told);
    }
}

/// The mirror `id` is built: the ropes tied to it find their end.
pub(super) fn peer_came(net: &Gd<Object>, id: i64) {
    NAMES.with(|n| {
        if !n
            .slots
            .iter()
            .any(|slot| net.get(&slot.peer).try_to::<i64>().is_ok_and(|p| p == id))
        {
            return;
        }
        if let Some(prop) = held::<Node3D>(net, &n.k.prop).filter(|p| p.is_inside_tree())
            && !authoritative(&n.k, net)
        {
            draw_ropes(n, &prop, net, Some(id));
        }
    });
}

/// `PlaylotNpcNet`: which weapon is in its hands and the four numbers a watcher's model plays.
pub(super) fn pull_weapon(net: &mut Gd<Object>) {
    NAMES.with(|n| {
        let k = &n.k;
        let Some(prop) = held::<Node3D>(net, &k.prop) else {
            return;
        };
        let weapon = prop.get(&k.weapon_id);
        let weapon = if weapon.is_nil() {
            GString::new()
        } else {
            weapon.stringify()
        };
        write(net, &k.net_weapon, weapon);
        let Some(rig) = held::<Object>(&prop, &k.zee_rig) else {
            return;
        };
        let Some(arsenal) = held::<Object>(&rig, &k.arsenal) else {
            return;
        };
        write(
            net,
            &k.net_fire_seq,
            read::<i64>(&rig, &k.fire_seq).rem_euclid(FIRE_SEQ_WRAP),
        );
        write(net, &k.net_fire_kind, read::<i64>(&rig, &k.fire_kind));
        write(
            net,
            &k.net_reloading,
            arsenal.get(&k.reloading).booleanize(),
        );
        write(
            net,
            &k.net_switching,
            read::<i64>(&arsenal, &k.switch_done_tick) >= 0,
        );
    });
}

/// Tells the script when what is in the hands, or what it is doing, is not what it last showed.
pub(super) fn weapon_arrived(net: &mut Gd<Object>) {
    NAMES.with(|n| {
        let k = &n.k;
        if authoritative(k, net) {
            return;
        }
        let busy = i64::from(read::<bool>(net, &k.net_reloading))
            | i64::from(read::<bool>(net, &k.net_switching)) << 1;
        if busy != read::<i64>(net, &k.shown_busy)
            || read::<i64>(net, &k.net_fire_seq) != read::<i64>(net, &k.seen_fire_seq)
            || read::<GString>(net, &k.net_weapon) != read::<GString>(net, &k.shown_weapon)
        {
            write(net, &k.shown_busy, busy);
            if NPC.own(net) & 1 != 0 || !NPC.extends(net) {
                net.call(&k.show_weapon_state, &[]);
            } else {
                weapon_state(net);
            }
        }
    });
}

#[cfg(all(feature = "playlot", feature = "weapon_net"))]
fn show_weapon(net: &mut Gd<Object>) {
    use crate::game_frame::obj;
    use godot::classes::Script;
    thread_local! {
        static ZEE:Option<Gd<Script>>=try_load::<Script>("res://game/playlot_zee.gd").ok();
        static ART:Option<Gd<Script>>=try_load::<Script>("res://game/playlot_zee_art.gd").ok();
        static HANDS:Option<Gd<Script>>=try_load::<Script>("res://game/entities/npc_hands.gd").ok();
    }
    let id = net.get("net_weapon").stringify();
    if id == net.get("_shown_weapon").stringify() {
        return;
    }
    let Some(mut prop) = obj(net, "prop").and_then(|p| p.try_cast::<Node3D>().ok()) else {
        return;
    };
    net.set("_shown_weapon", &id.to_variant());
    if let Some(mut model) = obj(net, "_model").and_then(|p| p.try_cast::<Node3D>().ok()) {
        model.queue_free();
        net.set("_model", &Variant::nil());
    }
    if id.is_empty() {
        return;
    }
    let hands = if let Some(hands) = obj(net, "_hands") {
        hands
    } else {
        let Some(mut factory) = HANDS.with(|s| s.clone()) else {
            return;
        };
        let Ok(mut hands) = factory.call("new", &[]).try_to::<Gd<Node3D>>() else {
            return;
        };
        hands.set_name("Hands");
        prop.add_child(&hands);
        hands.set_position(Vector3::new(0.35, 0.25, -0.35));
        net.set("_hands", &hands.to_variant());
        hands.upcast()
    };
    let Some(mut zee) = ZEE.with(|s| s.clone()) else {
        return;
    };
    let Some(mut art) = ART.with(|s| s.clone()) else {
        return;
    };
    let definition = zee.call("find_def", vslice![StringName::from(&id)]);
    let key = zee.call("zee_id", vslice![definition]);
    let weapon = art.call("art_for", vslice![key]);
    if weapon.is_nil() {
        return;
    }
    let Ok(mut model) = art.call("new_world_model", &[]).try_to::<Gd<Node3D>>() else {
        return;
    };
    if !model.call("attach_to", vslice![hands]).booleanize() {
        model.free();
        return;
    }
    net.set("_model", &model.to_variant());
    model.call("equip", vslice![weapon]);
}
pub(crate) fn weapon_state(net: &mut Gd<Object>) {
    #[cfg(all(feature = "playlot", feature = "weapon_net"))]
    {
        if NPC.own(net) & 2 != 0 {
            net.call("_show_weapon", &[]);
        } else {
            show_weapon(net);
        }
        if let Some(model) = crate::game_frame::obj(net, "_model") {
            let seen = net.get("_seen_fire_seq").to::<i64>();
            let answer = crate::gs_weapon::GSSimWeaponPull::new_gd().bind().watch(
                Some(net.clone()),
                Some(model),
                seen,
                false,
                15.,
                15.,
            );
            net.set("_seen_fire_seq", &answer.at("seq"));
            return;
        }
    }
    let seen_fire_seq_now = net.get("net_fire_seq");
    net.set("_seen_fire_seq", &seen_fire_seq_now);
}
