//! Local spectator input and presentation for the arena clients.
use crate::game_frame::obj;
use crate::spectate_camera::host::{self, controls};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
const HOOKS: &[&str] = &[
    "is_spectating",
    "is_roaming",
    "_watched_through_eyes",
    "toggle_roam",
    "spectate_step",
];
static DR: Stock = Stock::new("dr_client.gd", HOOKS);
static HS: Stock = Stock::new("hs_client.gd", HOOKS);
static MM: Stock = Stock::new("mm_client.gd", HOOKS);
static PH: Stock = Stock::new("ph_client.gd", HOOKS);
fn stock(client: &Obj) -> Option<&'static Stock> {
    [&DR, &HS, &MM, &PH]
        .into_iter()
        .find(|stock| stock.extends(client))
}
fn viewer(client: &Obj) -> Option<(Obj, GString)> {
    let host = obj(client, "game").and_then(|game| obj(&game, "spectate"))?;
    Some((host, obj(client, "player")?.get("player_id").stringify()))
}
pub(crate) fn status(client: &mut Obj, roaming: bool) -> bool {
    let mask = if roaming { 2 } else { 1 };
    if stock(client).is_none_or(|s| s.own(client) & mask != 0) {
        return client
            .call(
                if roaming {
                    "is_roaming"
                } else {
                    "is_spectating"
                },
                &[],
            )
            .booleanize();
    }
    current(client, roaming)
}
pub(crate) fn current(client: &Obj, roaming: bool) -> bool {
    let Some((host, id)) = viewer(client) else {
        return false;
    };
    let mode = host::watching(&host, &id).0;
    if roaming { mode == 6 } else { mode != 0 }
}
pub(crate) fn through(client: &mut Obj) -> Option<Obj> {
    if stock(client).is_some_and(|s| s.own(client) & 4 != 0) {
        return client.call("_watched_through_eyes", &[]).try_to().ok();
    }
    if !status(client, false) {
        return None;
    }
    let (host, id) = viewer(client)?;
    let (mode, target) = host::watching(&host, &id);
    if !matches!(mode, 2 | 4) {
        return None;
    }
    obj(client, "game")?
        .get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(&StringName::from(&target))?
        .try_to()
        .ok()
}
fn notice(client: &Obj, text: &GString) {
    if let Some(mut chat) = obj(client, "chat") {
        chat.call("notice", vslice![*text]);
    }
}
fn relay(bridge: &mut Obj, direction: i64, roam: bool, prop: bool) {
    if let Some((ask, kind)) = super::outgoing(bridge, roam) {
        let body = if roam && !prop {
            PackedByteArray::from(&[0u8][..])
        } else {
            super::ask(direction, roam)
        };
        ask(bridge, kind, &body);
    } else if roam {
        bridge.call(
            if prop {
                "ask_spectate_roam"
            } else {
                "ask_roam"
            },
            &[],
        );
    } else {
        bridge.call("ask_spectate", vslice![direction]);
    }
}
pub(crate) fn input(client: &mut Obj, direction: i64, roam: bool) {
    let prop = PH.extends(client);
    if roam {
        if !status(client, false) {
            return;
        }
        if prop {
            if !status(client, true)
                && let Some((host, key)) = viewer(client)
                && !host::allowed(&host, &key)
            {
                notice(client, &GString::from("Free camera is off on this server."));
                return;
            }
        } else {
            client.set("_free_cam", &Variant::nil());
            client.set("_roam_look", &Vector2::ZERO.to_variant());
        }
    }
    if (!roam || prop)
        && let Some(mut audio) = obj(client, "audio")
    {
        audio.call("click", &[]);
    }
    if let Some(mut bridge) = obj(client, "bridge") {
        relay(&mut bridge, direction, roam, prop);
        return;
    }
    let Some((mut host, key)) = viewer(client) else {
        return;
    };
    let result = if roam {
        controls::toggle(&mut host, &key)
    } else {
        controls::step(&mut host, &key, direction)
    };
    if let Ok(result) = result.try_to::<Obj>()
        && !result.get("ok").booleanize()
        && let Some(error) = obj(&result, "error")
    {
        notice(client, &error.get("message").stringify());
    }
}
