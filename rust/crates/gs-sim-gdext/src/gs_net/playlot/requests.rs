//! A request is always attributed to its transport peer. A READY can arrive before a
//! player is assigned, and is the sole request that can precede a seat.
use super::events::{key, text};
use super::{GSSimPlaylotNet, Obj, ask, broadcast, flag, obj, tell, whole};
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

pub(super) fn receive(mut bridge: Obj, peer: i64, kind: i64, r: &mut Reader) {
    if kind == 0 {
        super::scene::admit(&mut bridge, peer);
        return;
    }
    let session = int(&bridge
        .get("_player_of_peer")
        .call("get", &[peer.to_variant()]));
    if session == 0 {
        return;
    }
    let Some(mut game) = obj(&bridge, "game") else {
        return;
    };
    let id = key(session);
    match kind {
        1..=3 => {
            let item = StringName::from(&text(r, 64)).to_variant();
            if r.exhausted {
                return;
            }
            let item = item.to::<StringName>();
            match kind {
                1 => super::tools::spawn(&mut bridge, &game, &id, &item),
                2 => super::gear::give(&mut bridge, &game, session, &id, &item),
                _ => super::gear::select(&mut bridge, &game, session, &id, &item),
            }
        }
        4 => {
            game.call("undo", &[id]);
        }
        5 => {
            if let Some(mut props) = obj(&game, "props") {
                props.call("clear_player", &[id]);
            }
        }
        6 => {
            game.call("spawn_player", &[id]);
        }
        7 => {
            let action = r.read_bits(8);
            if let Some(mut timer) = obj(&game, "run_timer") {
                timer.call("checkpoint", &[id, action.to_variant()]);
            }
        }
        8 => {
            game.call("rock_the_vote", &[id]);
        }
        9 => {
            let index = r.read_bits(8);
            let styles = bridge.get("_style_ids");
            let style = if index < crate::net_glue::len(&styles) {
                styles.call("get", &[index.to_variant()])
            } else {
                StringName::from("normal").to_variant()
            };
            if game.call("set_player_style", &[id, style]).booleanize() {
                let join = super::joins::join_body(&mut bridge, session);
                broadcast(&bridge, 1, &join);
            }
        }
        10 => {
            let result = game.call("use_vehicle", &[id]);
            if !crate::net_glue::prop(&result, "ok").booleanize() {
                let error = crate::net_glue::prop(&result, "error");
                let text = crate::net_glue::prop(&error, "message");
                let mut w = Writer::new();
                w.write_varint(session);
                write_text(&mut w, &text.stringify().to_string(), 256);
                tell(&bridge, peer, 10, &PackedByteArray::from(w.bytes));
            }
        }
        11 => {
            let channel = StringName::from(&text(r, 24));
            let line = text(r, 200);
            if !r.exhausted {
                bridge.emit_signal(
                    "say_requested",
                    &[peer.to_variant(), channel.to_variant(), line.to_variant()],
                );
            }
        }
        12 => {
            let token = text(r, 48);
            bridge.emit_signal("vote_requested", &[peer.to_variant(), token.to_variant()]);
        }
        13 => {
            let count = r.read_bits(4).min(8);
            let mut pairs = VarArray::new();
            for _ in 0..count {
                let slot = text(r, 32);
                let item = text(r, 32);
                if r.exhausted {
                    return;
                }
                pairs.push(&varray![&slot, &item].to_variant());
            }
            bridge.emit_signal(
                "loadout_requested",
                &[peer.to_variant(), pairs.to_variant()],
            );
        }
        14 => {
            if let Some(inventory) = obj(&bridge, "inventory_net") {
                super::inventory::asked(inventory, peer, session, r);
            }
        }
        15 => {
            let mut arm = VarDictionary::new();
            arm.set("id", &StringName::from(&text(r, 64)));
            if r.bit_pos < r.end {
                arm.set("sub", r.read_bits(8));
                arm.set("payload", &text(r, 512));
            } else {
                arm.set("sub", 0);
                arm.set("payload", "");
            }
            if !r.exhausted {
                arm.set("ok", true);
                super::tools::arm(&mut bridge, &mut game, peer, session, &id, arm);
            }
        }
        _ => {}
    }
}

fn item(bridge: &Obj, kind: i64, id: StringName) {
    let mut w = Writer::new();
    write_text(&mut w, &id.to_string(), 64);
    ask(bridge, kind, &PackedByteArray::from(w.bytes));
}

pub(super) fn arm(bridge: &Obj, sub: i64, id: StringName, payload: &str) {
    let mut w = Writer::new();
    write_text(&mut w, &id.to_string(), 64);
    w.write_bits(sub, 8);
    write_text(&mut w, payload, 512);
    ask(bridge, 15, &PackedByteArray::from(w.bytes));
}

#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        let bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server"))
            || crate::net_packets::stock_name(&message)
                .is_none_or(|name| name.stringify() != "pg.request")
        {
            return;
        }
        if let Ok(body) = message.get("body").try_to::<PackedByteArray>() {
            receive(
                bridge,
                whole(&message, "sender_peer_id"),
                whole(&message, "kind"),
                &mut Reader::new(body.as_slice()),
            );
        }
    }
    #[func(gd_self)]
    fn ask_ready(this: Gd<Self>) {
        ask(&this.upcast(), 0, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_spawn_prop(this: Gd<Self>, prop_id: StringName) {
        item(&this.upcast(), 1, prop_id)
    }
    #[func(gd_self)]
    fn ask_weapon(this: Gd<Self>, weapon_id: StringName) {
        item(&this.upcast(), 2, weapon_id)
    }
    #[func(gd_self)]
    fn ask_tool(this: Gd<Self>, tool_id: StringName) {
        item(&this.upcast(), 3, tool_id)
    }
    #[func(gd_self)]
    fn ask_arm(this: Gd<Self>, prop_id: StringName) {
        item(&this.upcast(), 15, prop_id)
    }
    /// Puts one of this player's saved builds down in front of them.
    #[func(gd_self)]
    fn ask_load_build(this: Gd<Self>, build_name: GString) {
        arm(&this.upcast(), 5, StringName::from(&build_name), "")
    }
    /// Starts an addon's menu entry, `key` being `addon/item`, at the point looked at.
    #[func(gd_self)]
    fn ask_addon_item(this: Gd<Self>, key: GString, at: Vector3) {
        let point = varray![f64::from(at.x), f64::from(at.y), f64::from(at.z)];
        let payload = Json::stringify(&point.to_variant()).to_string();
        arm(&this.upcast(), 6, StringName::from(&key), &payload)
    }
    #[func(gd_self)]
    fn ask_undo(this: Gd<Self>) {
        ask(&this.upcast(), 4, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_clear_mine(this: Gd<Self>) {
        ask(&this.upcast(), 5, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_restart(this: Gd<Self>) {
        ask(&this.upcast(), 6, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_checkpoint(this: Gd<Self>, action: i64) {
        ask(
            &this.upcast(),
            7,
            &PackedByteArray::from(&[action.max(0) as u8][..]),
        )
    }
    #[func(gd_self)]
    fn ask_rtv(this: Gd<Self>) {
        ask(&this.upcast(), 8, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_use_vehicle(this: Gd<Self>) {
        ask(&this.upcast(), 10, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_drop_weapon(this: Gd<Self>) {
        super::drop_weapon(&this.upcast())
    }
    #[func(gd_self)]
    fn ask_flashlight(this: Gd<Self>) {
        arm(&this.upcast(), 8, StringName::default(), "")
    }
    #[func(gd_self)]
    fn ask_multi_mode(this: Gd<Self>, mode: StringName) {
        arm(&this.upcast(), 9, mode, "")
    }
    #[func(gd_self)]
    fn ask_multi_raise(this: Gd<Self>, raised: bool) {
        arm(
            &this.upcast(),
            10,
            StringName::default(),
            if raised { "1" } else { "0" },
        )
    }
    #[func(gd_self)]
    fn ask_multi_spawn(this: Gd<Self>, kind: GString, item_id: StringName) {
        arm(&this.upcast(), 11, item_id, &kind.to_string())
    }
    #[func(gd_self)]
    fn ask_tool_mode(this: Gd<Self>, mode: StringName, settings: VarDictionary) {
        arm(
            &this.upcast(),
            1,
            mode,
            &Json::stringify(&settings.to_variant()).to_string(),
        )
    }
    #[func(gd_self)]
    fn ask_npc_weapon(this: Gd<Self>, weapon_id: StringName) {
        arm(&this.upcast(), 2, weapon_id, "")
    }
    #[func(gd_self)]
    fn ask_spawn_weapon(this: Gd<Self>, weapon_id: StringName) {
        arm(&this.upcast(), 3, weapon_id, "")
    }
    #[func(gd_self)]
    fn ask_builds(this: Gd<Self>) {
        arm(&this.upcast(), 4, StringName::default(), "")
    }
    #[func(gd_self)]
    fn say(this: Gd<Self>, channel_id: StringName, text: GString) {
        if text.to_string().trim().is_empty() {
            return;
        }
        let mut w = Writer::new();
        write_text(&mut w, &channel_id.to_string(), 24);
        write_text(&mut w, &text.to_string(), 200);
        ask(&this.upcast(), 11, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn vote(this: Gd<Self>, token: GString) {
        if token.to_string().trim().is_empty() {
            return;
        }
        let mut w = Writer::new();
        write_text(&mut w, &token.to_string(), 48);
        ask(&this.upcast(), 12, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn publish_loadout(this: Gd<Self>, pairs: AnyArray) {
        let mut w = Writer::new();
        let count = pairs.len().min(8);
        w.write_bits(count as i64, 4);
        for i in 0..count {
            let Ok(pair) = pairs.at(i).try_to::<AnyArray>() else {
                return;
            };
            if pair.len() < 2 {
                return;
            }
            for field in 0..2 {
                write_text(&mut w, &pair.at(field).stringify().to_string(), 32);
            }
        }
        ask(&this.upcast(), 13, &PackedByteArray::from(w.bytes));
    }
}
