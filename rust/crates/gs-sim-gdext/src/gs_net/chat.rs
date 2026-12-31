//! The bounded chat line shared by Zombie Zone and Playlot.
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;

fn text(r: &mut Reader, size: i64) -> GString {
    PackedByteArray::from(r.read_bytes(size)).get_string_from_utf8()
}

pub(crate) fn read(bridge: &Obj, r: &mut Reader) -> VarDictionary {
    let mut wire = VarDictionary::new();
    wire.set("n", r.read_varint());
    wire.set("t", r.read_bits(32));
    wire.set("c", &text(r, 24));
    let kind = r.read_bits(4);
    let names = bridge.get("CHAT_KINDS");
    let value = if kind < crate::net_glue::len(&names) {
        names.call("get", &[kind.to_variant()])
    } else {
        "say".to_variant()
    };
    wire.set("k", &value);
    for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
        wire.set(field, &text(r, limit));
    }
    let player = r.read_varint();
    if player > 0 {
        let mut meta = VarDictionary::new();
        meta.set("p", player);
        wire.set("x", &meta);
    }
    wire.set("ok", !r.exhausted);
    wire
}

pub(crate) fn write(bridge: &Obj, wire: &VarDictionary) -> PackedByteArray {
    let field = |name: &str| wire.get(name).unwrap_or_default();
    let mut w = Writer::new();
    w.write_varint(int(&field("n")));
    w.write_bits(int(&field("t")), 32);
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
    w.write_bits(int(&names.call("find", &[kind.to_variant()])).max(0), 4);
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
    let id = field("x")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|meta| meta.get("p"))
        .map_or(0, |id| int(&id));
    w.write_varint(id.max(0));
    PackedByteArray::from(w.bytes)
}

/// The common arena request carries a channel and a line, with separate caps.
#[cfg(feature = "net_core")]
pub(crate) fn ask_say(bridge: &mut Obj, channel: &StringName, text: &GString) -> bool {
    use crate::stock::Stock;
    let payload = || {
        let mut writer = Writer::new();
        write_text(&mut writer, &channel.to_string(), 24);
        write_text(&mut writer, &text.to_string(), 200);
        PackedByteArray::from(writer.bytes)
    };
    macro_rules! arena {
        ($file:literal,$send:path) => {{
            static BRIDGE: Stock = Stock::new($file, &["ask_say", "_ask"]);
            if BRIDGE.extends(bridge) && BRIDGE.own(bridge) == 0 {
                $send(bridge, 1, &payload());
                return true;
            }
        }};
    }
    #[cfg(feature = "deathrun")]
    arena!("dr_net_bridge.gd", crate::deathrun_port::net::ask_view);
    #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
    arena!(
        "hs_net_bridge_state.gd",
        crate::hide_seek_port::net::ask_view
    );
    #[cfg(all(feature = "brain", feature = "doors", feature = "crowd"))]
    arena!("mm_net_bridge.gd", crate::murder::net::ask_view);
    #[cfg(all(feature = "seek", feature = "brain"))]
    arena!("ph_net_bridge.gd", super::prop_hunt::ask);
    #[cfg(feature = "witches")]
    {
        static LM: Stock = Stock::new("lm_net_bridge_client.gd", &["ask_say", "ask_act", "_ask"]);
        if LM.extends(bridge) && LM.own(bridge) == 0 {
            crate::lm_port::net::events::ask_say(bridge, channel, text);
            return true;
        }
    }
    static DD: Stock = Stock::new("dd_net_bridge.gd", &["ask_say", "ask_act", "_ask"]);
    if DD.extends(bridge) && DD.own(bridge) == 0 {
        crate::delivery::net::ask_act(
            bridge,
            &GString::from("say"),
            vdict! {"channel"=>&GString::from(channel),"text"=>text},
        );
        return true;
    }
    false
}

/// A stock router can send the already addressed line directly to the game's
/// reliable channel. A game overriding either the line or transport keeps its hook.
#[cfg(feature = "net_core")]
pub(super) fn send(bridge: &mut Obj, peer: i64, wire: &VarDictionary) -> bool {
    use crate::stock::Stock;
    macro_rules! arena {
        ($file:literal,$kind:literal,$channel:path) => {{
            static BRIDGE: Stock = Stock::new($file, &["send_chat", "_tell"]);
            if BRIDGE.extends(bridge) && BRIDGE.own(bridge) == 0 {
                $channel.tell(bridge, peer, $kind, &write(bridge, wire));
                return true;
            }
        }};
    }
    #[cfg(all(
        feature = "deathrun",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    arena!("dr_net_bridge.gd", 11, crate::deathrun_port::net::CHANNEL);
    #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
    arena!(
        "hs_net_bridge_state.gd",
        10,
        crate::hide_seek_port::net::CHANNEL
    );
    #[cfg(all(feature = "brain", feature = "doors", feature = "crowd"))]
    arena!("mm_net_bridge.gd", 10, crate::murder::net::CHANNEL);
    #[cfg(all(feature = "seek", feature = "brain"))]
    {
        static PH: Stock = Stock::new("ph_net_bridge.gd", &["send_chat"]);
        if PH.extends(bridge) && PH.own(bridge) == 0 {
            super::prop_hunt::tell(bridge, peer, 11, &write(bridge, wire));
            return true;
        }
    }
    #[cfg(feature = "witches")]
    {
        static LM: Stock = Stock::new("lm_net_bridge_client.gd", &["send_chat", "_tell"]);
        if LM.extends(bridge) && LM.own(bridge) == 0 {
            crate::lm_port::net::events::tell(bridge, peer, 6, wire.to_variant());
            return true;
        }
    }
    static DD: Stock = Stock::new("dd_net_bridge.gd", &["send_chat", "_tell"]);
    if DD.extends(bridge) && DD.own(bridge) == 0 {
        if crate::game_frame::obj(bridge, "link").is_some() {
            let field = |name: &str| wire.get(name).map_or_else(GString::new, |v| v.stringify());
            let line = format!("{}: {}", field("from"), field("text"));
            crate::delivery::net::tell(
                bridge,
                peer,
                5,
                &vdict! {"text"=>line,"tone"=>"chat","wire"=>wire}.to_variant(),
            );
        }
        return true;
    }
    false
}
