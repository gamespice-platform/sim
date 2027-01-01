//! Playlot's sequenced inventory protocol. A lost reply rewinds newer
//! predictions before the confirmed operation is inserted and replayed.
use super::{GSSimPlaylotInventory, Obj, Stock, answer, bags, flag, obj, resync, whole};
use crate::{any_dict, gs_net::moderation, inventory_runtime, net_glue::add};
use godot::prelude::*;
static NET: Stock = Stock::new(
    "playlot_inventory_net.gd",
    &[
        "_server_op",
        "buy",
        "_on_ack",
        "_on_doc",
        "_rewind",
        "_replay",
        "_index_of",
        "_ack",
    ],
);
fn reply(inventory: &mut Obj, peer: i64, sequence: i64, ok: bool, reason: &GString) {
    if NET.own(inventory) & 128 != 0 {
        inventory.call("_ack", vslice![peer, sequence, ok, *reason]);
    } else {
        answer(inventory, peer, sequence, ok, reason);
    }
}
fn ok(result: &Variant) -> bool {
    result.try_to::<Obj>().is_ok_and(|v| flag(&v, "ok"))
}
fn reason(result: &Variant) -> GString {
    result
        .try_to::<Obj>()
        .ok()
        .and_then(|v| obj(&v, "error"))
        .map_or_else(GString::new, |v| v.get("message").stringify())
}

pub(super) fn serve(
    inventory: &mut Obj,
    peer: i64,
    session: i64,
    key: &StringName,
    seq: i64,
    row: &VarDictionary,
) {
    if NET.own(inventory) & 1 != 0 {
        inventory.call("_server_op", vslice![peer, session, *key, seq, *row]);
        return;
    }
    let mut last = inventory.get("_last_seq").to::<VarDictionary>();
    if seq <= last.get(peer).map_or(0, |v| v.to::<i64>()) {
        return;
    }
    last.set(peer, seq);
    let kind = row.get("kind").map_or(0, |v| v.to::<i64>());
    if !matches!(kind, 0 | 1 | 2 | 5) {
        reply(
            inventory,
            peer,
            seq,
            false,
            &GString::from("that is the server's to do"),
        );
        return;
    }
    let Some(mut bags) = obj(inventory, "inventory") else {
        return;
    };
    let (Some(mut manager), Some(mut op)) = (
        bags::player(&mut bags, key),
        inventory_runtime::operation(row),
    ) else {
        return;
    };
    inventory.set("_applying_client", &true.to_variant());
    let result = inventory_runtime::apply(
        &mut manager,
        &mut op,
        &StringName::from(&format!("u{session}")),
    );
    inventory.set("_applying_client", &false.to_variant());
    reply(inventory, peer, seq, ok(&result), &reason(&result));
}

pub(super) fn buy(inventory: &mut Obj, peer: i64, session: i64, item: &StringName) -> Variant {
    if NET.own(inventory) & 2 != 0 {
        return inventory.call("buy", vslice![peer, session, *item]);
    }
    let Some(mut bags) = obj(inventory, "inventory").filter(|_| flag(inventory, "is_server"))
    else {
        return moderation::fail("state", "no inventory", "").to_variant();
    };
    let key = inventory
        .get("_bag_of_peer")
        .to::<VarDictionary>()
        .get(peer)
        .map_or_else(|| super::bag(inventory, session), |v| v.to());
    let mut result = bags::give(&mut bags, &key, item, true);
    if ok(&result)
        && let Ok(charge) = inventory.get("charge_fn").try_to::<Callable>()
        && charge.is_valid()
    {
        result = charge.call(vslice![StringName::from(&format!("u{session}")), *item]);
    }
    if !ok(&result) {
        if peer > 0
            && let Ok(notice) = inventory.get("notice_fn").try_to::<Callable>()
            && notice.is_valid()
        {
            notice.call(vslice![
                peer,
                format!("Cannot buy {item}: {}", reason(&result))
            ]);
        }
        return result;
    }
    bags::give(&mut bags, &key, item, false)
}
fn apply(manager: &mut Obj, row: &VarDictionary) -> bool {
    let Some(mut op) = inventory_runtime::operation(row) else {
        return false;
    };
    ok(&inventory_runtime::apply(
        manager,
        &mut op,
        &StringName::from("local"),
    ))
}
fn rewind(inventory: &mut Obj, manager: &mut Obj, queue: &Array<VarDictionary>) {
    if NET.own(inventory) & 16 != 0 {
        inventory.call("_rewind", vslice![*manager]);
        return;
    }
    for index in (0..queue.len()).rev() {
        let row = queue.at(index);
        if !row.at("lost").booleanize() {
            inventory_runtime::rollback(manager, &any_dict::element(&row.at("op")));
        }
    }
}
fn replay(inventory: &mut Obj, manager: &mut Obj, entries: Vec<VarDictionary>) {
    if NET.own(inventory) & 32 != 0 {
        let mut rows = VarArray::new();
        for entry in entries {
            rows.push(&entry.to_variant());
        }
        inventory.call("_replay", vslice![*manager, rows]);
        return;
    }
    inventory.set("_replaying", &true.to_variant());
    let mut queue = inventory.get("_in_flight").to::<Array<VarDictionary>>();
    for mut entry in entries {
        let lost = !apply(manager, &entry.at("op").to());
        entry.set("lost", lost);
        queue.push(&entry);
    }
    inventory.set("_replaying", &false.to_variant());
}

pub(super) fn received(inventory: &mut Obj, seq: i64, accepted: bool, reason: &GString) {
    if NET.own(inventory) & 4 != 0 {
        inventory.call("_on_ack", vslice![seq, accepted, *reason]);
        return;
    }
    let Some(mut manager) = bags::local(inventory) else {
        return;
    };
    let mut queue = inventory.get("_in_flight").to::<Array<VarDictionary>>();
    let position = if NET.own(inventory) & 64 != 0 {
        let at = inventory.call("_index_of", vslice![seq]).to::<i64>();
        (at >= 0 && at < queue.len() as i64).then_some(at as usize)
    } else {
        queue
            .iter_shared()
            .position(|row| row.at("seq").to::<i64>() == seq)
    };
    let Some(index) = position else { return };
    let head = queue.at(index);
    let op = head.at("op");
    if accepted && head.at("lost").booleanize() {
        queue.remove(index);
        resync(inventory);
        return;
    }
    if accepted && index == 0 {
        inventory_runtime::confirm(&mut manager, &any_dict::element(&op));
        queue.remove(0);
        add(inventory, "confirmed_count", 1);
        return;
    }
    if queue.len() > 48 {
        resync(inventory);
        return;
    }
    rewind(inventory, &mut manager, &queue);
    let rest = queue.iter_shared().skip(index + 1).collect();
    queue.clear();
    let mut diverged = false;
    if accepted {
        inventory.set("_replaying", &true.to_variant());
        let landed = apply(&mut manager, &op.to());
        inventory.set("_replaying", &false.to_variant());
        if landed {
            inventory_runtime::confirm(&mut manager, &any_dict::element(&op));
            add(inventory, "confirmed_count", 1);
        } else {
            diverged = true;
        }
    }
    add(
        inventory,
        "rolled_back_count",
        index as i64 + i64::from(!accepted),
    );
    replay(inventory, &mut manager, rest);
    if !accepted {
        inventory.emit_signal("refused", vslice![*reason]);
    }
    if diverged {
        resync(inventory);
    }
}

pub(super) fn adopt(inventory: &mut Obj, through: i64, document: &VarDictionary) {
    if NET.own(inventory) & 8 != 0 {
        inventory.call("_on_doc", vslice![through, *document]);
        return;
    }
    let Some(mut manager) = bags::local(inventory) else {
        return;
    };
    let result = inventory_runtime::adopt(&mut manager, document);
    if !ok(&result) {
        godot_warn!("The server's bag would not load: {}", reason(&result));
        return;
    }
    let mut queue = inventory.get("_in_flight").to::<Array<VarDictionary>>();
    let rest = queue
        .iter_shared()
        .filter(|row| row.at("seq").to::<i64>() > through)
        .collect();
    queue.clear();
    replay(inventory, &mut manager, rest);
}

#[godot_api(secondary)]
impl GSSimPlaylotInventory {
    #[func(gd_self)]
    fn _server_op(
        this: Gd<Self>,
        peer: i64,
        session: i64,
        key: StringName,
        seq: i64,
        op: VarDictionary,
    ) {
        let _entered = crate::stock::entered(&this, "_server_op");
        serve(&mut this.upcast(), peer, session, &key, seq, &op);
    }
    #[func(gd_self)]
    fn buy(this: Gd<Self>, peer: i64, session: i64, item: StringName) -> Variant {
        let _entered = crate::stock::entered(&this, "buy");
        self::buy(&mut this.upcast(), peer, session, &item)
    }
    #[func(gd_self)]
    fn _on_ack(this: Gd<Self>, seq: i64, accepted: bool, reason: GString) {
        let _entered = crate::stock::entered(&this, "_on_ack");
        received(&mut this.upcast(), seq, accepted, &reason)
    }
    #[func(gd_self)]
    fn _on_doc(this: Gd<Self>, through: i64, document: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_on_doc");
        adopt(&mut this.upcast(), through, &document)
    }
}
