//! The kill view of a game that is its own server (`GSKillViewSolo`): this tick's eyes, then the local player's clip on
//! the tick one is ready. Nothing of the script runs on any other tick.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::killview_tick::{clip_due, record_now};
use super::{float, object};

/// The solo kill view's tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillViewSolo {}

#[godot_api]
impl GSSimKillViewSolo {
    /// Records tick [param tick] of [param solo] (a `GSKillViewSolo`) and delivers the local player's ready clip.
    #[func]
    fn tick(&self, solo: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimKillViewSolo.tick");
        advance(&solo, tick);
    }
}

/// gs_killview_solo.gd `tick`.
pub(crate) fn advance(solo: &Gd<Object>, tick: i64) {
    let Some(mut server) = object(solo, "server") else {
        return;
    };
    if !object(&server, "rules").is_some_and(|r| r.get("enabled").booleanize()) {
        return;
    }
    let now = tick as f64 / float(&server.get("tick_rate"));
    record_now(&server, now);
    if !clip_due(&server, now) {
        return;
    }
    let me = hook(solo, "local_id_fn").map_or(Variant::nil(), |f| f.call(&[]));
    let ready = super::killview_clips::collect(&mut server, now, tick);
    let Some(deliver) = hook(solo, "deliver_fn").filter(|_| !me.is_nil()) else {
        return;
    };
    for clip in ready.iter_shared() {
        let Ok(clip) = clip.try_to::<AnyDictionary>() else {
            continue;
        };
        if clip.get("victim") == Some(me.clone()) {
            let part = |name: &str| clip.get(name).unwrap_or_default();
            #[cfg(feature = "figure")]
            if deliver
                .method_name()
                .is_some_and(|name| name == "_on_killview")
                && let Some(client) = deliver.object()
                && let Ok(listener) = client
                    .get("_weapon_listener")
                    .try_to::<Gd<crate::fc_client::recoil::GSSimFcRecoil>>()
                && let (Ok(data), Ok(info)) = (part("clip").try_to(), part("info").try_to())
            {
                listener.bind().killview(data, info, client);
                continue;
            }
            deliver.call(&[part("clip"), part("info")]);
        }
    }
}

fn hook(of: &Gd<Object>, name: &str) -> Option<Callable> {
    let hook = of.get(name).try_to::<Callable>().ok()?;
    hook.is_valid().then_some(hook)
}
