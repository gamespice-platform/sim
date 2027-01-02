//! One bounded queue, with a guard against relaying a site line back to its origin.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::{game_frame::obj, stock::Stock};
use godot::classes::Node;
use godot::prelude::*;
type Obj = Gd<Object>;
static RELAY: Stock = Stock::new("gs_chat_relay.gd", &["_enqueue", "_trim_queue", "_flush"]);
fn trim(relay: &mut Obj) {
    let Some(config) = obj(relay, "config") else {
        return;
    };
    let limit = config.get("max_queued").to::<i64>().max(0) as usize;
    let mut queue = relay.get("_queue").to::<Array<VarDictionary>>();
    let excess = queue.len().saturating_sub(limit);
    if excess == 0 {
        return;
    }
    for _ in 0..excess {
        queue.remove(0);
    }
    let dropped = (relay.get("_dropped").to::<i64>() + excess as i64).to_variant();
    relay.set("_dropped", &dropped);
}
fn flush(relay: &mut Obj) {
    if !relay.get("_sending").booleanize()
        && relay.get("_queue").booleanize()
        && obj(relay, "client").is_some()
    {
        relay.call("_send_batch", &[]);
    }
}
fn enqueue(relay: &mut Obj, mut row: VarDictionary) {
    if RELAY.own(relay) & 1 != 0 {
        relay.call("_enqueue", vslice![row]);
        return;
    }
    let Some(cfg) = obj(relay, "config") else {
        return;
    };
    let server = cfg.get("server_id").to::<i64>();
    if server > 0 {
        row.set("serverId", server)
    }
    relay.get("_queue").to::<Array<VarDictionary>>().push(&row);
    if RELAY.own(relay) & 2 != 0 {
        relay.call("_trim_queue", &[]);
    } else {
        trim(relay)
    }
    if RELAY.own(relay) & 4 != 0 {
        relay.call("_flush", &[]);
    } else {
        flush(relay)
    }
}
fn plain(text: &GString) -> GString {
    GString::from(&text.to_string().replace("[lb]", "[").replace("[rb]", "]"))
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimChatRelay {
    base: Base<Node>,
}
#[godot_api]
impl GSSimChatRelay {
    #[func(gd_self)]
    fn _on_message_accepted(this: Gd<Self>, message: Obj, _recipients: PackedInt32Array) {
        let mut relay = this.upcast::<Object>();
        let Some(cfg) = obj(&relay, "config") else {
            return;
        };
        if !cfg.get("enabled").booleanize()
            || !cfg.get("send_game_chat").booleanize()
            || relay.get("_announcing").booleanize()
            || !matches!(message.get("kind").to::<i64>(), 0 | 1)
        {
            return;
        }
        let Some(mut router) = obj(&relay, "router") else {
            return;
        };
        let text = message.get("text").stringify();
        if text.to_string().trim().is_empty()
            || message.get("channel") != router.call("default_channel", &[])
        {
            return;
        }
        let player = vdict! {"name"=>&plain(&message.get("sender_name").stringify()),"gameId"=>&message.get("sender_key")};
        enqueue(
            &mut relay,
            vdict! {"player"=>&player,"body"=>&plain(&text),"ts"=>&message.get("sent_at")},
        );
    }
    #[func(gd_self)]
    fn _enqueue(this: Gd<Self>, row: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_enqueue");
        enqueue(&mut this.upcast(), row)
    }
    #[func(gd_self)]
    fn _trim_queue(this: Gd<Self>) {
        trim(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _flush(this: Gd<Self>) {
        flush(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _on_poll(this: Gd<Self>) {
        let mut relay = this.upcast::<Object>();
        if !relay.get("_polling").booleanize()
            && obj(&relay, "client").is_some()
            && obj(&relay, "config").is_some_and(|cfg| cfg.get("enabled").booleanize())
        {
            relay.call("_poll", &[]);
        }
    }
    #[func(gd_self)]
    fn _deliver(this: Gd<Self>, row: VarDictionary, #[opt(default = false)] is_history: bool) {
        let mut relay = this.upcast::<Object>();
        let Some(cfg) = obj(&relay, "config") else {
            return;
        };
        let text = row.get("body").map_or_else(GString::new, |v| {
            GString::from(v.stringify().to_string().trim())
        });
        if text.is_empty()
            || (cfg.get("skip_muted").booleanize()
                && row.get("muted").is_some_and(|v| v.booleanize()))
        {
            return;
        }
        let author = row
            .get("author")
            .map_or_else(GString::new, |v| v.stringify());
        let id = row
            .get("authorId")
            .filter(|v| !v.is_nil())
            .map_or_else(GString::new, |v| v.stringify());
        let uid = if id.is_empty() {
            GString::new()
        } else {
            relay
                .get("uid_for_author")
                .to::<Callable>()
                .call(vslice![id])
                .stringify()
        };
        let received = (relay.get("_received").to::<i64>() + 1).to_variant();
        relay.set("_received", &received);
        let Some(mut router) = obj(&relay, "router") else {
            return;
        };
        let prefix = obj(&router, "rules").map_or_else(GString::new, |mut rules| {
            rules.call("command_prefix_of", vslice![text]).stringify()
        });
        if !prefix.is_empty() {
            if !is_history {
                relay.call("_handle_command", vslice![uid, author, text, prefix]);
            }
            return;
        }
        let label = GString::from(&format!(
            "[{}] {}",
            cfg.get("web_tag").stringify(),
            if author.is_empty() {
                "web".to_owned()
            } else {
                author.to_string()
            }
        ));
        relay.set("_announcing", &true.to_variant());
        let answer = router
            .call(
                "announce_from",
                vslice![text, label, uid, cfg.get("channel"), 0i64],
            )
            .try_to::<Obj>()
            .ok();
        relay.set("_announcing", &false.to_variant());
        if let Some(result) = answer {
            if result.get("ok").booleanize() {
                relay.emit_signal("site_line", vslice![author, uid, text]);
            } else if let Some(error) = obj(&result, "error") {
                crate::log_line::line(
                    "warn",
                    "chat.relay",
                    "a relayed line could not be announced",
                    &vdict! {"why"=>&error.get("message")},
                );
            }
        }
    }
}
