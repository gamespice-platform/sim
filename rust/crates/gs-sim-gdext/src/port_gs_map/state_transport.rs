//! The queue between a map's state messages and a game's channel: each peer's messages packed into as few payloads as
//! the channel allows, and a client's payloads unpacked and applied.

use godot::builtin::AnyArray;
use godot::classes::Json;
use godot::prelude::*;

use super::state_sync::{PARSE, apply_message, object, refusal};
use crate::map_movers::whole;
use crate::stock::Stock;

type Obj = Gd<Object>;

const BATCH: &str = "io_batch";

static TRANSPORT: Stock = Stock::new("gs_map_state_transport.gd", &["send"]);

/// The native queue behind `send`, when it is the stock transport's own `send` and nothing overrides it.
pub(super) fn queue_of(send: &Callable) -> Option<Gd<GSSimMapStateTransport>> {
    if send.method_name() != Some(StringName::from("send"))
        || send.get_bound_arguments_count() != 0
    {
        return None;
    }
    let transport = send.object()?;
    if !TRANSPORT.extends(&transport) || TRANSPORT.own(&transport) != 0 {
        return None;
    }
    transport.get("_native").try_to().ok()
}

/// The native half of `GSMapStateTransport`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapStateTransport {
    /// The script object holding `raw_send`, `max_bytes` and the counts. It owns this one, so it is known by id only.
    owner: i64,
    queues: Vec<(Variant, Vec<VarDictionary>)>,
}

/// Sends one payload. The game's channel may queue more or flush again: nothing is borrowed across it.
fn emit(owner: &mut Obj, raw_send: &Callable, peer: &Variant, batch: &mut Vec<VarDictionary>) {
    let batch = std::mem::take(batch);
    for (name, more) in [("payloads", 1), ("messages", batch.len() as i64)] {
        let total = whole(owner, name) + more;
        owner.set(name, &total.to_variant());
    }
    let payload = if batch.len() == 1 {
        batch[0].to_variant()
    } else {
        let messages: VarArray = batch.iter().map(ToGodot::to_variant).collect();
        vdict! {"type"=>&GString::from(BATCH),"messages"=>&messages}.to_variant()
    };
    raw_send.call(&[peer.clone(), payload]);
}

#[godot_api]
impl GSSimMapStateTransport {
    #[func]
    fn attach(&mut self, owner: Obj) {
        self.owner = owner.instance_id().to_i64();
    }

    #[func]
    pub(super) fn send(&mut self, peer: Variant, msg: VarDictionary) {
        match self.queues.iter_mut().find(|(to, _)| *to == peer) {
            Some((_, queue)) => queue.push(msg),
            None => self.queues.push((peer, vec![msg])),
        }
    }

    #[func(gd_self)]
    fn flush(mut this: Gd<Self>) {
        let (queues, owner) = {
            let mut me = this.bind_mut();
            if me.queues.is_empty() {
                return;
            }
            (std::mem::take(&mut me.queues), object(me.owner))
        };
        let Some(mut owner) = owner else {
            return;
        };
        let Ok(raw_send) = owner.get("raw_send").try_to::<Callable>() else {
            return;
        };
        if !raw_send.is_valid() {
            return;
        }
        let most = whole(&owner, "max_bytes");
        for (peer, queue) in queues {
            let mut batch = Vec::new();
            let mut size = 0;
            for msg in queue {
                let more = Json::stringify(&msg.to_variant()).len() as i64;
                if !batch.is_empty() && size + more > most {
                    emit(&mut owner, &raw_send, &peer, &mut batch);
                    size = 0;
                }
                batch.push(msg);
                size += more;
            }
            emit(&mut owner, &raw_send, &peer, &mut batch);
        }
    }

    /// The runtime's `settled` signal.
    #[func(gd_self)]
    fn settled(this: Gd<Self>, _tick: i64) {
        Self::flush(this);
    }

    /// Applies one payload on a client: how many changes it applied, or `[code, text]` when it is refused.
    #[func]
    fn receive(&self, mut io: Obj, mut sync: Obj, payload: VarDictionary) -> Variant {
        let kind = payload.get("type").unwrap_or_default().stringify();
        if kind != GString::from(BATCH) {
            return match apply_message(&mut sync, &mut io, &payload) {
                Ok(applied) => applied.to_variant(),
                Err(why) => refusal(why),
            };
        }
        let list = payload.get("messages").unwrap_or_default();
        let Ok(list) = list.try_to::<AnyArray>() else {
            return refusal((PARSE, "batch without messages"));
        };
        let mut applied = 0;
        for msg in list.iter_shared() {
            let Ok(msg) = msg.try_to::<VarDictionary>() else {
                return refusal((PARSE, "batch holds a non-message"));
            };
            match apply_message(&mut sync, &mut io, &msg) {
                Ok(more) => applied += more,
                Err(why) => return refusal(why),
            }
        }
        applied.to_variant()
    }
}
