//! Reliable state that precedes the first predicted tick of a Playlot client.
use super::{
    GSSimPlaylotNet, Obj,
    events::{key, obj_from, text},
    flag, obj, whole,
};
use crate::{
    gs_net::arena_join as join,
    net_bits::stream::{GSSimNetReader, write_text},
    stock::Stock,
};
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
static MID: Stock = Stock::new(
    "playlot_net_bridge_mid.gd",
    &[
        "_adopt_tick_rate",
        "_adopt_movement",
        "_mirror_owner",
        "_claim_local_player",
        "_apply_hello",
        "_apply_weapon",
    ],
);
static BRIDGE: Stock = Stock::new("playlot_net_bridge.gd", &["_apply_join"]);
static BASE: Stock = Stock::new("playlot_net_bridge_base.gd", &["_join_body"]);
fn owner(bridge: &mut Obj, id: i64) -> i64 {
    if MID.own(bridge) & 4 != 0 {
        return bridge.call("_mirror_owner", vslice![id]).to();
    }
    if id <= 0 || id != whole(bridge, "local_player_id") {
        return 0;
    }
    obj(bridge, "net").map_or(0, |net| whole(&net, "local_peer_id").max(0))
}
fn claim(bridge: &mut Obj) {
    if MID.own(bridge) & 8 != 0 {
        bridge.call("_claim_local_player", &[]);
        return;
    }
    let peer = owner(bridge, whole(bridge, "local_player_id"));
    join::claim(bridge, peer);
}
pub(super) fn speed(game: &Obj) -> Vector3 {
    obj(game, "config").map_or(Vector3::new(7., 1.15, 20.), |c| {
        Vector3::new(
            c.get("move_speed").to::<f64>() as f32,
            c.get("jump_height").to::<f64>() as f32,
            c.get("move_gravity").to::<f64>() as f32,
        )
    })
}
fn adopt(bridge: &mut Obj, game: &mut Obj, movement: Vector3) {
    if MID.own(bridge) & 2 != 0 {
        bridge.call("_adopt_movement", vslice![movement]);
        return;
    }
    if movement != Vector3::ZERO {
        game.call("set_movement", vslice![movement.x, movement.y, movement.z]);
    }
}
pub(super) fn movement(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    if r.end - r.bit_pos < 96 {
        return;
    }
    let speed = Vector3::new(
        r.read_float32() as f32,
        r.read_float32() as f32,
        r.read_float32() as f32,
    );
    if (1.0..=30.0).contains(&speed.x)
        && (0.2..=5.0).contains(&speed.y)
        && (2.0..=60.0).contains(&speed.z)
    {
        adopt(bridge, game, speed);
    }
}
fn map(game: &mut Obj, id: StringName) {
    let current = obj(game, "maps").and_then(|maps| obj(&maps, "current"));
    if current.is_none_or(|item| item.get("id").to::<StringName>() != id) {
        game.call("change_map", vslice![id]);
    }
}
fn hello(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let rate = r.read_bits(9);
    let tick = r.read_varint();
    let level = StringName::from(&text(r, 64));
    if r.exhausted {
        return;
    }
    bridge.set("local_player_id", &id.to_variant());
    if let Some(mut inventory) = obj(bridge, "inventory_net") {
        super::inventory::hello(&mut inventory, id);
    }
    if MID.own(bridge) & 1 != 0 {
        bridge.call("_adopt_tick_rate", vslice![rate]);
    } else {
        join::rate(bridge, rate);
    }
    movement(bridge, game, r);
    join::sync(bridge, tick);
    if !level.is_empty() {
        map(game, level);
    }
    claim(bridge);
    bridge.emit_signal("hello_received", vslice![id]);
}
pub(super) fn join_body(bridge: &mut Obj, id: i64) -> PackedByteArray {
    if BASE.own(bridge) != 0 {
        return bridge.call("_join_body", vslice![id]).to();
    }
    let Some(behaviour) = obj_from(bridge, "_behaviours", id) else {
        return PackedByteArray::new();
    };
    let (Some(identity), Some(player)) = (obj(&behaviour, "identity"), obj(&behaviour, "player"))
    else {
        return PackedByteArray::new();
    };
    let style = obj(&player, "movement_style")
        .map_or_else(|| StringName::from("normal"), |s| s.get("id").to());
    let skins = player.get("skins").to::<PackedInt32Array>();
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(whole(&identity, "net_id"));
    write_text(
        &mut w,
        &player.get("display_name").stringify().to_string(),
        64,
    );
    w.write_bits(join::style_index(bridge, &style), 8);
    for i in 0..3 {
        w.write_bits(
            skins.get(i).map_or(0, |x| (i64::from(x) + 1).clamp(0, 255)),
            8,
        );
    }
    PackedByteArray::from(w.bytes)
}
fn joined(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let net_id = r.read_varint();
    let name = text(r, 64);
    let style = r.read_bits(8);
    let mut skins = PackedInt32Array::new();
    if r.end - r.bit_pos >= 8 {
        for _ in 0..3 {
            skins.push(r.read_bits(8) as i32 - 1);
        }
        if skins.as_slice().iter().all(|x| *x < 0) {
            skins.clear();
        }
    }
    if r.exhausted {
        return;
    }
    let key = key(id);
    if let Some(mut player) = join::player(game, &key) {
        player.set("display_name", &name.to_variant());
    } else {
        let Ok(mut player) = game.call("add_player", vslice![key, name]).try_to::<Obj>() else {
            return;
        };
        player.set("sampler", &Variant::nil());
        player.set("samples_input", &false.to_variant());
        let peer = owner(bridge, id);
        if !join::register(bridge, &player, peer, net_id) {
            game.call("remove_player", vslice![key]);
            return;
        }
    }
    let style = join::style(bridge, style);
    game.call("set_player_style", vslice![key, style]);
    if let Some(mut player) = join::player(game, &key) {
        player.call("set_skins", vslice![skins]);
    }
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn weapon(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let item = StringName::from(&text(r, 64));
    if r.exhausted {
        return;
    }
    if let Some(mut art) = crate::stock::beside(game, "playlot.gd", "playlot_zee_art.gd") {
        let def = game.call("weapon_def", vslice![item]);
        art.call("show_held", vslice![join::player(game, &key(id)), def]);
    }
    if let Some(mut behaviour) = obj_from(bridge, "_behaviours", id) {
        #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
        if let Ok(wire) = behaviour
            .get("_wire")
            .try_to::<Gd<crate::playlot_port::seat::GSSimPlaylotSeatWire>>()
        {
            wire.bind().held(behaviour.clone());
        } else {
            behaviour.call("held_changed", &[]);
        }
        #[cfg(not(all(feature = "motor", feature = "net_pack", feature = "weapon_net")))]
        behaviour.call("held_changed", &[]);
    }
    bridge.emit_signal("weapon_changed", vslice![id, item]);
}
pub(super) fn json(text: &GString) -> Option<VarDictionary> {
    let mut parser = Json::new_gd();
    if parser.parse(text) != godot::global::Error::OK {
        return None;
    }
    parser.get_data().try_to().ok()
}
pub(super) fn event(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) {
    let custom = match kind {
        0 if MID.own(bridge) & 16 != 0 => Some("_apply_hello"),
        1 if BRIDGE.own(bridge) != 0 => Some("_apply_join"),
        7 if MID.own(bridge) & 32 != 0 => Some("_apply_weapon"),
        _ => None,
    };
    if let Some(method) = custom {
        if let Some(mut factory) = obj(bridge, "_reader_type") {
            let reader = factory.call("new", vslice![PackedByteArray::from(r.bytes)]);
            bridge.call(method, &[reader]);
        }
        return;
    }
    match kind {
        0 => hello(bridge, game, r),
        1 => joined(bridge, game, r),
        2 => {
            let id = r.read_varint();
            join::release(bridge, id);
            game.call("remove_player", vslice![key(id)]);
            bridge.emit_signal("roster_changed", vslice![id]);
        }
        3 => map(game, StringName::from(&text(r, 64))),
        7 => weapon(bridge, game, r),
        20 => {
            let mut list = Array::<VarDictionary>::new();
            let count = r.read_bits(7).min(64);
            for _ in 0..count {
                let name = text(r, 32);
                let props = r.read_bits(8);
                let custom = r.read_bits(1) != 0;
                list.push(&vdict! {"name"=>&name,"props"=>props,"custom"=>custom});
            }
            if !r.exhausted {
                bridge.emit_signal("builds_received", vslice![list]);
            }
        }
        21 => {
            let net_id = r.read_varint();
            let name = text(r, 64);
            let settings = text(r, 512);
            let refused = text(r, 256);
            if r.exhausted {
                return;
            }
            let values = if settings.is_empty() {
                Some(VarDictionary::new())
            } else {
                json(&settings)
            };
            if let Some(settings) = values {
                bridge.emit_signal("selection_received",vslice![vdict!{"net_id"=>net_id,"name"=>&name,"settings"=>&settings,"refused"=>&refused,"ok"=>true}]);
            }
        }
        24 => {
            let level = StringName::from(&text(r, 64));
            let count = r.read_varint();
            if !(0..=256).contains(&count) {
                return;
            }
            let mut ids = PackedInt64Array::new();
            for _ in 0..count {
                ids.push(r.read_varint());
            }
            if !r.exhausted {
                super::scene::toys(bridge, level, ids);
            }
        }
        25 => {
            let name = text(r, 48);
            let body = text(r, 900);
            if !r.exhausted
                && let Some(data) = json(&body)
                && let Some(mut addons) = obj(game, "addons")
            {
                addons.call("deliver", vslice![name, data]);
            }
        }
        _ => {}
    }
}
#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        let bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|n| !flag(&n, "is_server"))
            || crate::net_packets::stock_name(&message).is_none_or(|n| n.stringify() != "pg.event")
        {
            return;
        }
        let body = message.get("body").to::<PackedByteArray>();
        let kind = whole(&message, "kind");
        let mut r = Reader::new(body.as_slice());
        if kind == 18 {
            if let Some(inventory) = obj(&bridge, "inventory_net") {
                super::inventory::heard(inventory, &mut r);
            }
        } else {
            super::events::receive(bridge, kind, &mut r);
        }
    }
    #[func(gd_self)]
    fn _style_index(this: Gd<Self>, style_id: StringName) -> i64 {
        let _entered = crate::stock::entered(&this, "_style_index");
        join::style_index(&mut this.upcast(), &style_id)
    }
    #[func(gd_self)]
    fn _style_id(this: Gd<Self>, index: i64) -> StringName {
        let _entered = crate::stock::entered(&this, "_style_id");
        join::style(&mut this.upcast(), index)
    }
    #[func(gd_self)]
    fn _build_entity(this: Gd<Self>, player: Obj, peer_id: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_build_entity");
        join::build(&mut this.upcast(), &player, peer_id)
    }
    #[func(gd_self)]
    fn _release_entity(this: Gd<Self>, session_id: i64) {
        let _entered = crate::stock::entered(&this, "_release_entity");
        join::release(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _join_body(this: Gd<Self>, session_id: i64) -> PackedByteArray {
        let _entered = crate::stock::entered(&this, "_join_body");
        join_body(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _adopt_tick_rate(this: Gd<Self>, rate: i64) {
        join::rate(&this.upcast(), rate)
    }
    #[func(gd_self)]
    fn _mirror_owner(this: Gd<Self>, session_id: i64) -> i64 {
        let _entered = crate::stock::entered(&this, "_mirror_owner");
        owner(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _claim_local_player(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_claim_local_player");
        claim(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _movement_of_game(this: Gd<Self>) -> Vector3 {
        obj(&this.upcast(), "game").map_or(Vector3::ZERO, |g| speed(&g))
    }
    #[func(gd_self)]
    fn _adopt_movement(this: Gd<Self>, movement: Vector3) {
        let _entered = crate::stock::entered(&this, "_adopt_movement");
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            adopt(&mut bridge, &mut game, movement);
        }
    }
    #[func(gd_self)]
    fn _apply_hello(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| hello(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _apply_join(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| joined(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _apply_weapon(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| weapon(&mut bridge, &mut game, r));
        }
    }
}
