//! Fatal Contact's MORE sub-kinds for flying knives and the weapon catalogue sent on sign-on.
use super::dispatch::GSSimFcTransportNode;
use crate::game_frame::obj;
use crate::knives::{mirror, wire};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::{at, flag, int, len};
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
static BRIDGE: Stock = Stock::new("fc_net_bridge.gd", &["_knife_body", "_follow_weapon_packs"]);
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn encode(
    id: i64,
    owner: i64,
    phase: i64,
    victim: i64,
    at: Vector3,
    motion: Vector3,
    glide: bool,
    turn: Vector3,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(0);
    wire::write(&mut w, id, owner, phase, victim, at, motion, glide, turn);
    PackedByteArray::from(w.bytes)
}
fn stock_body(
    bridge: &Obj,
    id: i64,
    owner: i64,
    phase: i64,
    victim: i64,
    at: Vector3,
    motion: Vector3,
) -> PackedByteArray {
    let (glide, turn) = obj(bridge, "game")
        .and_then(|game| obj(&game, "knives"))
        .map_or((false, Vector3::ZERO), |mut layer| {
            mirror::turn(&mut layer, id)
        });
    encode(id, owner, phase, victim, at, motion, glide, turn)
}
pub(crate) fn body(
    bridge: &mut Obj,
    id: i64,
    owner: i64,
    phase: i64,
    victim: i64,
    at: Vector3,
    motion: Vector3,
) -> PackedByteArray {
    if BRIDGE.own(bridge) & 1 != 0 {
        return bridge
            .call("_knife_body", vslice![id, owner, phase, victim, at, motion])
            .to();
    }
    stock_body(bridge, id, owner, phase, victim, at, motion)
}
fn sum(ids: &Variant) -> i64 {
    let names = (0..len(ids))
        .map(|i| at(ids, i).stringify().to_string())
        .collect::<Vec<_>>();
    int(&names.join(" ").to_variant().call("hash", &[]))
}
pub(crate) fn packs(list: &PackedStringArray, ids: &Variant) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(4);
    w.write_varint(list.len() as i64);
    for name in list.as_slice() {
        write_text(&mut w, &name.to_string(), 64);
    }
    w.write_varint(sum(ids));
    PackedByteArray::from(w.bytes)
}
fn read_packs(reader: &mut Reader) -> VarDictionary {
    let mut packs = PackedStringArray::new();
    let count = reader.read_varint();
    if !(0..=64).contains(&count) {
        return vdict! {"packs"=>&packs,"sum"=>0,"ok"=>false};
    }
    for _ in 0..count {
        packs.push(&PackedByteArray::from(reader.read_bytes(64)).get_string_from_utf8());
    }
    let sum = reader.read_varint();
    vdict! {"packs"=>&packs,"sum"=>sum,"ok"=>!reader.exhausted}
}
fn follow(bridge: &mut Obj, row: &VarDictionary) {
    if !row.at("ok").booleanize() {
        return;
    }
    let Some(mut roles) = obj(bridge, "_signon_roles") else {
        return;
    };
    let refused = roles.call("follow", &[row.at("packs"), row.at("sum")]);
    if refused.booleanize() {
        bridge.emit_signal("weapons_refused", &[refused]);
    }
}
pub(crate) fn receive(bridge: &mut Obj, code: i64, mut reader: Gd<GSSimNetReader>) {
    if code == 4 {
        if !obj(bridge, "net").is_some_and(|net| !flag(&net, "is_server")) {
            return;
        }
        let row = reader.bind_mut().cursor(read_packs);
        if BRIDGE.own(bridge) & 2 != 0 {
            bridge.call("_follow_weapon_packs", &[row.to_variant()]);
        } else {
            follow(bridge, &row);
        }
        return;
    }
    let row = reader.bind_mut().cursor(wire::read);
    if !row.at("ok").booleanize() {
        return;
    }
    let Some(mut layer) = obj(bridge, "game").and_then(|game| obj(&game, "knives")) else {
        return;
    };
    mirror::receive(
        &mut layer,
        int(&row.at("id")),
        int(&row.at("owner")),
        int(&row.at("phase")),
        int(&row.at("victim")),
        row.at("at").to(),
        row.at("motion").to(),
        row.at("glide").booleanize(),
        row.at("turn").to(),
    );
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcKnifeWire {}
#[godot_api]
impl GSSimFcKnifeWire {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn write_knife(
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
        #[opt(default = false)] glide: bool,
        #[opt(default=Vector3::ZERO)] turn: Vector3,
    ) -> PackedByteArray {
        encode(id, owner, phase, victim, at, motion, glide, turn)
    }
    #[func]
    fn read_more(mut reader: Gd<GSSimNetReader>) -> i64 {
        reader.bind_mut().cursor(|r| r.read_varint())
    }
    #[func]
    fn read_knife(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(wire::read)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcWeaponPacks {}
#[godot_api]
impl GSSimFcWeaponPacks {
    #[func]
    fn write(list: PackedStringArray, ids: Array<StringName>) -> PackedByteArray {
        packs(&list, &ids.to_variant())
    }
    #[func]
    fn sum(ids: Array<StringName>) -> i64 {
        sum(&ids.to_variant())
    }
    #[func]
    fn read(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(read_packs)
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn _knife_body(
        this: Gd<Self>,
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
    ) -> PackedByteArray {
        stock_body(&this.upcast(), id, owner, phase, victim, at, motion)
    }
    #[func(gd_self)]
    fn _on_knife_changed(
        this: Gd<Self>,
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
    ) {
        let mut bridge = this.upcast();
        let packet = body(&mut bridge, id, owner, phase, victim, at, motion);
        crate::fatal_contact::send::event(&mut bridge, 0, 31, packet);
    }
    #[func(gd_self)]
    fn _follow_weapon_packs(this: Gd<Self>, told: VarDictionary) {
        follow(&mut this.upcast(), &told);
    }
}
