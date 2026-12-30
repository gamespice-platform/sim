//! The kill view of a game that is its own server (`GSKillViewSolo`): this tick's eyes, then the local player's clip on
//! the tick one is ready. Nothing of the script runs on any other tick.

use godot::builtin::{AnyArray, AnyDictionary};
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
    let ready = server.call("collect", &[now.to_variant(), tick.to_variant()]);
    let Ok(ready) = ready.try_to::<AnyArray>() else {
        return;
    };
    let Some(deliver) = hook(solo, "deliver_fn").filter(|_| !me.is_nil()) else {
        return;
    };
    for clip in ready.iter_shared() {
        let Ok(clip) = clip.try_to::<AnyDictionary>() else {
            continue;
        };
        if clip.get("victim") == Some(me.clone()) {
            let part = |name: &str| clip.get(name).unwrap_or_default();
            deliver.call(&[part("clip"), part("info")]);
        }
    }
}

fn hook(of: &Gd<Object>, name: &str) -> Option<Callable> {
    let hook = of.get(name).try_to::<Callable>().ok()?;
    hook.is_valid().then_some(hook)
}
