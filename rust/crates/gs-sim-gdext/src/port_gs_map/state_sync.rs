//! A map's changing state on the wire: the server's changes gathered and sent once per settled tick, and a client's
//! messages checked and applied whole.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::entity_state::{apply, int, real};
use crate::map_movers::{flag, whole};

type Obj = Gd<Object>;

const MAX_CHANGES: usize = 4096;
const MAX_ENTITIES: usize = 8192;
const MAX_KEYS: usize = 64;
const MAX_TICK_JUMP_SECONDS: i64 = 86400;

pub(super) const PARSE: &str = "parse";
const INVALID: &str = "invalid";
const STATE: &str = "state";

#[derive(Default)]
struct Tally {
    applied: i64,
    refused: i64,
    ignored: i64,
}

impl Tally {
    fn one(&mut self, io: &mut Obj, index: i64, key: &str, value: &Variant, tick: i64) {
        let found = io
            .get("_by_index")
            .to::<VarDictionary>()
            .get(index)
            .and_then(|v| v.try_to::<Obj>().ok());
        let Some(mut node) = found else {
            self.refused += 1;
            return;
        };
        // A door side is a finite number in [-1, 1]; anything else is a forged value.
        if key == "side" && !real(value).is_some_and(|v| v.abs() <= 1.0) {
            self.refused += 1;
        } else if apply(io, &mut node, key, value, tick) {
            self.applied += 1;
        } else {
            self.ignored += 1;
        }
    }
}

fn too_big(snapshot: bool, msg: &VarDictionary) -> Option<&'static str> {
    if snapshot {
        let entities = msg.get("entities")?.try_to::<AnyDictionary>().ok()?;
        if entities.len() > MAX_ENTITIES {
            return Some("snapshot has too many entities");
        }
        entities
            .iter_shared()
            .any(|(_, v)| {
                v.try_to::<AnyDictionary>()
                    .is_ok_and(|keys| keys.len() > MAX_KEYS)
            })
            .then_some("snapshot entity has too many keys")
    } else {
        let changes = msg.get("changes")?.try_to::<AnyArray>().ok()?;
        (changes.len() > MAX_CHANGES).then_some("state message has too many changes")
    }
}

fn take(
    io: &mut Obj,
    msg: &VarDictionary,
    tally: &mut Tally,
) -> Result<(), (&'static str, &'static str)> {
    let kind = msg.get("type").unwrap_or_default().stringify().to_string();
    let snapshot = kind == "io_snapshot";
    if !snapshot && kind != "io_state" {
        return Err((PARSE, "not a map state message"));
    }
    let raw = msg.get("tick").unwrap_or_default();
    let Some(time) = real(&raw) else {
        return Err((PARSE, "state message without a tick"));
    };
    if flag(io, "authoritative") {
        return Err((
            STATE,
            "an authoritative runtime takes no state from outside",
        ));
    }
    if raw.get_type() == VariantType::FLOAT && (!time.is_finite() || time.abs() > 1.0e12) {
        return Err((INVALID, "state message tick is not a usable number"));
    }
    let tick = int(&raw);
    let now = whole(io, "now");
    if tick < now {
        return Err((INVALID, "state message older than the clock"));
    }
    if tick.saturating_sub(now) > whole(io, "rate") * MAX_TICK_JUMP_SECONDS {
        return Err((INVALID, "state message jumps the clock too far"));
    }
    if let Some(why) = too_big(snapshot, msg) {
        return Err((INVALID, why));
    }
    io.set("now", &tick.to_variant());
    if snapshot {
        let entities = msg.get("entities").unwrap_or_default();
        let Ok(entities) = entities.try_to::<AnyDictionary>() else {
            return Err((PARSE, "snapshot without entities"));
        };
        for (index, state) in entities.iter_shared() {
            let Ok(state) = state.try_to::<AnyDictionary>() else {
                continue;
            };
            let index = int(&index);
            for (key, value) in state.iter_shared() {
                tally.one(io, index, &key.stringify().to_string(), &value, tick);
            }
        }
    } else {
        let changes = msg.get("changes").unwrap_or_default();
        let Ok(changes) = changes.try_to::<AnyArray>() else {
            return Err((PARSE, "state message without changes"));
        };
        for change in changes.iter_shared() {
            match change.try_to::<AnyArray>() {
                Ok(c) if c.len() == 3 => {
                    let key = c.at(1).stringify().to_string();
                    tally.one(io, int(&c.at(0)), &key, &c.at(2), tick);
                }
                _ => tally.refused += 1,
            }
        }
    }
    Ok(())
}

/// Takes one message into `io` and counts it on `sync`: how many changes it applied, or why it is refused whole.
pub(super) fn apply_message(
    sync: &mut Obj,
    io: &mut Obj,
    msg: &VarDictionary,
) -> Result<i64, (&'static str, &'static str)> {
    let mut tally = Tally::default();
    let answer = take(io, msg, &mut tally);
    for (name, more) in [
        ("applied", tally.applied),
        ("refused", tally.refused),
        ("ignored", tally.ignored),
    ] {
        if more > 0 {
            let total = whole(sync, name) + more;
            sync.set(name, &total.to_variant());
        }
    }
    answer.map(|()| tally.applied)
}

/// A refusal as the scripts read it: `[code, text]`.
pub(super) fn refusal((code, text): (&'static str, &'static str)) -> Variant {
    varray![&GString::from(code), &GString::from(text)].to_variant()
}

/// The native half of `GSMapStateSync`: it listens to the runtime's own signals, so a change costs no script call.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapStateSync {
    /// The script object holding `send_fn`, `peers` and `skip_keys`. It owns this one, so it is known by id only.
    sync: i64,
    io: i64,
    pending: VarArray,
}

pub(super) fn object(id: i64) -> Option<Obj> {
    (id != 0)
        .then(|| Gd::try_from_instance_id(InstanceId::from_i64(id)).ok())
        .flatten()
}

#[godot_api]
impl GSSimMapStateSync {
    #[func]
    fn attach(&mut self, sync: Obj, io: Obj) {
        self.sync = sync.instance_id().to_i64();
        self.io = io.instance_id().to_i64();
    }

    #[func(gd_self)]
    fn changed(mut this: Gd<Self>, entity: Obj, key: Variant, value: Variant, _tick: i64) {
        let (sync, io) = {
            let me = this.bind();
            (object(me.sync), object(me.io))
        };
        let (Some(sync), Some(io)) = (sync, io) else {
            return;
        };
        let key = key.stringify();
        let skipped = sync
            .get("skip_keys")
            .try_to::<PackedStringArray>()
            .is_ok_and(|keys| keys.as_slice().contains(&key));
        if skipped || !flag(&io, "authoritative") {
            return;
        }
        let change = varray![&entity.get("index"), &key, &value];
        this.bind_mut().pending.push(&change.to_variant());
    }

    /// Sends what changed. `send_fn` may reach a game rule that changes the map again: nothing is borrowed across it.
    #[func(gd_self)]
    fn settled(mut this: Gd<Self>, tick: i64) {
        let (all, sync) = {
            let mut me = this.bind_mut();
            if me.pending.is_empty() {
                return;
            }
            (std::mem::take(&mut me.pending), object(me.sync))
        };
        let Some(sync) = sync else {
            return;
        };
        let peers = sync.get("peers").to::<AnyArray>().duplicate_shallow();
        let Ok(send) = sync.get("send_fn").try_to::<Callable>() else {
            return;
        };
        if peers.is_empty() || !send.is_valid() {
            return;
        }
        // A round restart on a large map can change more than one message may hold.
        let mut from = 0;
        while from < all.len() {
            let to = (from + MAX_CHANGES).min(all.len());
            let changes: VarArray = if from == 0 && to == all.len() {
                all.clone()
            } else {
                (from..to).map(|i| all.at(i)).collect()
            };
            let msg = vdict! {"type"=>&GString::from("io_state"),"tick"=>tick,"changes"=>&changes};
            match super::state_transport::queue_of(&send) {
                Some(mut queue) => {
                    let mut queue = queue.bind_mut();
                    for peer in peers.iter_shared() {
                        queue.send(peer, msg.clone());
                    }
                }
                None => {
                    for peer in peers.iter_shared() {
                        send.call(&[peer, msg.to_variant()]);
                    }
                }
            }
            from = to;
        }
    }

    /// Takes one message into `io`: how many changes it applied, or `[code, text]` when it is refused whole.
    #[func]
    fn apply(&self, mut sync: Obj, mut io: Obj, msg: VarDictionary) -> Variant {
        match apply_message(&mut sync, &mut io, &msg) {
            Ok(applied) => applied.to_variant(),
            Err(why) => refusal(why),
        }
    }
}
