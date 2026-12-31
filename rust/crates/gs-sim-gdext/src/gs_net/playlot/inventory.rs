//! One bag per peer. A predicted operation keeps its sequence through the server's
//! acknowledgement and document, and a missed reply asks for a fresh document.
use super::{Obj, flag, obj, whole};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::{add, int};
use crate::stock::Stock;
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

static STOCK: Stock = Stock::new(
    "playlot_inventory_net.gd",
    &["flush", "poll", "_send_doc", "resync", "on_ask", "on_tell"],
);

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotInventory {
    base: Base<Node>,
}

fn text(r: &mut Reader, max: i64) -> GString {
    PackedByteArray::from(r.read_bytes(max)).get_string_from_utf8()
}

fn send(inventory: &Obj, peer: i64, body: PackedByteArray) {
    let Ok(tell) = inventory.get("tell_fn").try_to::<Callable>() else {
        return;
    };
    if !tell.is_valid() {
        return;
    }
    if let Some(bridge) = tell.object()
        && tell.method_name().is_some_and(|m| m == "_inventory_tell")
        && super::BRIDGE.extends(&bridge)
    {
        super::tell(&bridge, peer, 18, &body);
    } else {
        tell.call(&[peer.to_variant(), body.to_variant()]);
    }
}

fn ask(inventory: &Obj, body: PackedByteArray) {
    let Ok(ask) = inventory.get("ask_fn").try_to::<Callable>() else {
        return;
    };
    if !ask.is_valid() {
        return;
    }
    if let Some(bridge) = ask.object()
        && ask.method_name().is_some_and(|m| m == "_inventory_ask")
        && super::BRIDGE.extends(&bridge)
    {
        super::ask(&bridge, 14, &body);
    } else {
        ask.call(&[body.to_variant()]);
    }
}

fn document(inventory: &mut Obj, peer: i64, key: StringName, through: i64) {
    if STOCK.own(inventory) & 4 != 0 {
        inventory.call(
            "_send_doc",
            &[peer.to_variant(), key.to_variant(), through.to_variant()],
        );
        return;
    }
    let Some(mut bags) = obj(inventory, "inventory") else {
        return;
    };
    if !inventory.get("tell_fn").call("is_valid", &[]).booleanize() {
        return;
    }
    let Some(mut manager) = bags
        .call("for_player", &[key.to_variant()])
        .try_to::<Obj>()
        .ok()
    else {
        return;
    };
    let text = Json::stringify(&manager.call("to_dictionary", &[])).to_string();
    if text.len() > 12000 {
        godot_error!("A bag is too big to send: {}", key);
        return;
    }
    let mut w = Writer::new();
    w.write_bits(1, 2);
    w.write_varint(through.max(0));
    write_text(&mut w, &text, 12000);
    send(inventory, peer, PackedByteArray::from(w.bytes));
    add(inventory, "docs_sent", 1);
}

pub(super) fn flush(mut inventory: Obj) {
    if STOCK.own(&inventory) & 1 != 0 {
        inventory.call("flush", &[]);
        return;
    }
    let dirty = inventory.get("_dirty");
    if !flag(&inventory, "is_server") || !dirty.booleanize() {
        return;
    }
    let Ok(keys) = dirty.call("keys", &[]).try_to::<AnyArray>() else {
        return;
    };
    dirty.call("clear", &[]);
    for key in keys.iter_shared() {
        let peer = inventory
            .get("_peer_of_bag")
            .call("get", std::slice::from_ref(&key));
        if int(&peer) > 0 {
            let through = inventory
                .get("_last_seq")
                .call("get", std::slice::from_ref(&peer));
            document(
                &mut inventory,
                int(&peer),
                StringName::from(&key.stringify()),
                int(&through),
            );
        }
    }
}

fn resync(inventory: &mut Obj) {
    if STOCK.own(inventory) & 8 != 0 {
        inventory.call("resync", &[]);
        return;
    }
    if !inventory.get("ask_fn").call("is_valid", &[]).booleanize() {
        return;
    }
    let now = inventory.get("now_fn").call("call", &[]);
    inventory.set("_last_resync_at", &now);
    add(inventory, "resyncs_asked", 1);
    let mut w = Writer::new();
    w.write_bits(1, 2);
    w.write_varint(whole(inventory, "_seq").max(0));
    ask(inventory, PackedByteArray::from(w.bytes));
}

pub(super) fn poll(mut inventory: Obj) {
    if STOCK.own(&inventory) & 2 != 0 {
        inventory.call("poll", &[]);
        return;
    }
    if flag(&inventory, "is_server") {
        return;
    }
    let Ok(pending) = inventory.get("_in_flight").try_to::<AnyArray>() else {
        return;
    };
    if pending.is_empty() {
        return;
    }
    let now = int(&inventory.get("now_fn").call("call", &[]));
    let first = pending.at(0).call("get", &["at".to_variant()]);
    if now - int(&first) >= 3000 && now - whole(&inventory, "_last_resync_at") >= 3000 {
        resync(&mut inventory);
    }
}

fn operation(seq: i64, op: &VarDictionary) -> PackedByteArray {
    let number = |field: &str, default: i64| op.get(field).map_or(default, |value| int(&value));
    let name = |field: &str| {
        op.get(field)
            .map(|value| value.stringify().to_string())
            .unwrap_or_default()
    };
    let mut w = Writer::new();
    w.write_bits(0, 2);
    w.write_varint(seq.max(0));
    w.write_bits(number("kind", 0).clamp(0, 7), 3);
    write_text(&mut w, &name("from"), 48);
    w.write_varint(number("from_uid", 0).max(0));
    write_text(&mut w, &name("to"), 48);
    let cell = op
        .get("cell")
        .and_then(|value| value.try_to::<AnyArray>().ok())
        .filter(|cell| cell.len() >= 2);
    for i in 0..2 {
        w.write_svarint(
            cell.as_ref()
                .map_or(0, |cell| int(&cell.at(i)))
                .clamp(-1, 254),
        );
    }
    w.write_bits(
        i64::from(op.get("rotated").is_some_and(|v| v.booleanize())),
        1,
    );
    w.write_varint(number("to_uid", 0).max(0));
    w.write_varint(number("count", 1).max(0));
    write_text(&mut w, &name("item"), 64);
    PackedByteArray::from(w.bytes)
}

fn read_op(r: &mut Reader) -> VarDictionary {
    let mut op = VarDictionary::new();
    op.set("kind", r.read_bits(3));
    op.set("from", text(r, 48));
    op.set("from_uid", r.read_varint());
    op.set("to", text(r, 48));
    op.set("cell", varray![r.read_svarint(), r.read_svarint()]);
    op.set("rotated", r.read_bits(1) != 0);
    op.set("to_uid", r.read_varint());
    op.set("count", r.read_varint());
    op.set("item", text(r, 64));
    op.set("state", VarDictionary::new());
    op
}

static KEYS: Stock = Stock::new("playlot_inventory_net.gd", &["bag_key", "admit", "release"]);
pub(super) fn bag(inventory: &Obj, id: i64) -> StringName {
    if KEYS.own(inventory) & 1 != 0 {
        return inventory.clone().call("bag_key", vslice![id]).to();
    }
    if let Ok(key) = inventory.get("bag_key_fn").try_to::<Callable>()
        && key.is_valid()
    {
        let name = key.call(vslice![id]).stringify();
        if !name.is_empty() {
            return StringName::from(&name);
        }
    }
    super::events::key(id).to()
}
pub(super) fn admit(inventory: &mut Obj, peer: i64, id: i64) {
    if KEYS.own(inventory) & 2 != 0 {
        inventory.call("admit", vslice![peer, id]);
        return;
    }
    if !flag(inventory, "is_server") || obj(inventory, "inventory").is_none() || peer <= 0 {
        return;
    }
    let key = bag(inventory, id);
    inventory
        .get("_peer_of_bag")
        .to::<VarDictionary>()
        .set(&key, peer);
    inventory
        .get("_bag_of_peer")
        .to::<VarDictionary>()
        .set(peer, &key);
    inventory
        .get("_last_seq")
        .to::<VarDictionary>()
        .set(peer, 0i64);
    document(inventory, peer, key.clone(), 0);
    inventory.get("_dirty").to::<VarDictionary>().remove(&key);
}
pub(super) fn release(inventory: &mut Obj, peer: i64, id: i64) {
    if KEYS.own(inventory) & 4 != 0 {
        inventory.call("release", vslice![peer, id]);
        return;
    }
    let Some(mut bags) = obj(inventory, "inventory").filter(|_| flag(inventory, "is_server"))
    else {
        return;
    };
    let key = inventory
        .get("_bag_of_peer")
        .to::<VarDictionary>()
        .remove(peer)
        .map_or_else(|| bag(inventory, id), |v| v.to::<StringName>());
    let mut owners = inventory.get("_peer_of_bag").to::<VarDictionary>();
    if owners.get(&key).is_some_and(|v| int(&v) == peer) {
        owners.remove(&key);
    }
    inventory
        .get("_last_seq")
        .to::<VarDictionary>()
        .remove(peer);
    inventory.get("_dirty").to::<VarDictionary>().remove(&key);
    if key.to_variant() == super::events::key(id) {
        bags.call("forget", vslice![key]);
    }
}
pub(super) fn asked(mut inventory: Obj, peer: i64, session: i64, r: &mut Reader) {
    if !flag(&inventory, "is_server")
        || obj(&inventory, "inventory").is_none()
        || peer <= 0
        || session == 0
    {
        return;
    }
    let key = inventory
        .get("_bag_of_peer")
        .call("get", &[peer.to_variant()]);
    let key = if key.is_nil() {
        bag(&inventory, session).to_variant()
    } else {
        key
    };
    match r.read_bits(2) {
        0 => {
            let seq = r.read_varint();
            let op = read_op(r);
            if !r.exhausted {
                inventory.call(
                    "_server_op",
                    &[
                        peer.to_variant(),
                        session.to_variant(),
                        key,
                        seq.to_variant(),
                        op.to_variant(),
                    ],
                );
            }
        }
        1 => {
            let seq = r.read_varint();
            if r.exhausted {
                return;
            }
            let last = inventory.get("_last_seq");
            let through = int(&last.call("get", &[peer.to_variant()])).max(seq);
            last.call("set", &[peer.to_variant(), through.to_variant()]);
            document(
                &mut inventory,
                peer,
                StringName::from(&key.stringify()),
                through,
            );
            inventory.get("_dirty").call("erase", &[key]);
        }
        2 => {
            let id = StringName::from(&text(r, 64));
            if !r.exhausted {
                inventory.call(
                    "buy",
                    &[peer.to_variant(), session.to_variant(), id.to_variant()],
                );
            }
        }
        _ => {}
    }
}

pub(super) fn heard(mut inventory: Obj, r: &mut Reader) {
    if flag(&inventory, "is_server") || obj(&inventory, "inventory").is_none() {
        return;
    }
    match r.read_bits(2) {
        0 => {
            let seq = r.read_varint();
            let ok = r.read_bits(1) != 0;
            let reason = text(r, 120);
            if !r.exhausted {
                inventory.call(
                    "_on_ack",
                    &[seq.to_variant(), ok.to_variant(), reason.to_variant()],
                );
            }
        }
        1 => {
            let through = r.read_varint();
            let doc = text(r, 12000);
            if !r.exhausted
                && let Ok(doc) = Json::parse_string(&doc).try_to::<VarDictionary>()
            {
                inventory.call("_on_doc", &[through.to_variant(), doc.to_variant()]);
            } else {
                godot_warn!("The server sent a bag this client could not read");
            }
        }
        _ => {}
    }
}

pub(super) fn hello(inventory: &mut Obj, id: i64) {
    static HELLO: Stock = Stock::new("playlot_inventory_net.gd", &["on_hello"]);
    if HELLO.own(inventory) != 0 {
        inventory.call("on_hello", vslice![id]);
        return;
    }
    if flag(inventory, "is_server") {
        return;
    }
    let Some(mut bags) = obj(inventory, "inventory") else {
        return;
    };
    let keys = bags.call("keys", &[]).to::<godot::builtin::AnyArray>();
    for key in keys.iter_shared() {
        bags.call("forget", &[key]);
    }
    inventory.set("_bag_key", &super::events::key(id));
    inventory.get("_in_flight").call("clear", &[]);
    inventory.set("_seq", &0i64.to_variant());
}
#[godot_api]
impl GSSimPlaylotInventory {
    #[func(gd_self)]
    fn bag_key(this: Gd<Self>, session_id: i64) -> StringName {
        bag(&this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn admit(this: Gd<Self>, peer_id: i64, session_id: i64) {
        admit(&mut this.upcast(), peer_id, session_id)
    }
    #[func(gd_self)]
    fn release(this: Gd<Self>, peer_id: i64, session_id: i64) {
        release(&mut this.upcast(), peer_id, session_id)
    }
    #[func(gd_self)]
    fn on_hello(this: Gd<Self>, session_id: i64) {
        hello(&mut this.upcast(), session_id);
    }

    #[func(gd_self)]
    fn flush(this: Gd<Self>) {
        flush(this.upcast());
    }
    #[func(gd_self)]
    fn poll(this: Gd<Self>) {
        poll(this.upcast());
    }
    #[func(gd_self)]
    fn resync(this: Gd<Self>) {
        resync(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _send_doc(this: Gd<Self>, peer_id: i64, key: StringName, through: i64) {
        document(&mut this.upcast(), peer_id, key, through);
    }
    #[func(gd_self)]
    fn _ack(this: Gd<Self>, peer_id: i64, seq: i64, accepted: bool, reason: GString) {
        let mut inventory = this.upcast::<Object>();
        if !inventory.get("tell_fn").call("is_valid", &[]).booleanize() {
            return;
        }
        let mut w = Writer::new();
        w.write_bits(0, 2);
        w.write_varint(seq.max(0));
        w.write_bits(i64::from(accepted), 1);
        write_text(&mut w, &reason.to_string(), 120);
        send(&inventory, peer_id, PackedByteArray::from(w.bytes));
        add(&mut inventory, "acks_sent", 1);
    }
    #[func(gd_self)]
    fn _on_predicted(this: Gd<Self>, op_dict: VarDictionary) {
        let mut inventory = this.upcast::<Object>();
        if flag(&inventory, "_replaying") {
            return;
        }
        let seq = whole(&inventory, "_seq") + 1;
        inventory.set("_seq", &seq.to_variant());
        let mut row = VarDictionary::new();
        row.set("seq", seq);
        row.set("op", &op_dict);
        row.set("at", inventory.get("now_fn").call("call", &[]));
        row.set("lost", false);
        inventory
            .get("_in_flight")
            .call("append", &[row.to_variant()]);
        ask(&inventory, operation(seq, &op_dict));
    }
    #[func(gd_self)]
    fn on_ask(this: Gd<Self>, peer_id: i64, session_id: i64, mut reader: Gd<GSSimNetReader>) {
        reader
            .bind_mut()
            .cursor(|r| asked(this.upcast(), peer_id, session_id, r));
    }
    #[func(gd_self)]
    fn on_tell(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| heard(this.upcast(), r));
    }
}
