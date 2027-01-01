//! `GSSimNetUnsent`: one client tick over the players the server stopped sending, so a client neither draws them nor stops
//! at them: who came back, and every few ticks who fell behind. Fatal Contact's `fc_net_unsent.gd` calls it, with no script
//! twin; the list of hidden players stays the script's.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetUnsent {
    #[init(val = [
        "identity", "player", "net_id", "predicted", "last_state_tick", "unsent", "visible", "newest_tick", "remove_at",
        "append", "_native_only", "_native",
    ].map(StringName::from))]
    k: [StringName; 12],
    /// The interpolator has a `newest_tick` of its own (a game's override): it is asked, not the library's tracks.
    #[var]
    scripted: bool,
    /// `replay` at the last step.
    replayed: bool,
}

const IDENTITY: usize = 0;
const PLAYER: usize = 1;
const NET_ID: usize = 2;
const PREDICTED: usize = 3;
const LAST_STATE_TICK: usize = 4;
const UNSENT: usize = 5;
const VISIBLE: usize = 6;
const NEWEST_TICK: usize = 7;
const REMOVE_AT: usize = 8;
const APPEND: usize = 9;
const NATIVE_ONLY: usize = 10;
const NATIVE: usize = 11;

#[godot_api]
impl GSSimNetUnsent {
    #[constant]
    const API: i64 = 2;

    /// Shows again the players of [param hidden] whose newest state in [param interpolator] is at most [param gap] ticks
    /// behind the local player's, and with [param look] hides those of [param nets] (by player id) further behind.
    /// [param on] false shows everyone. [param replay]: a replay poses the bodies, so none is taken off the screen, and the
    /// hidden ones show from the step it starts to the one it ends.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        nets: AnyDictionary,
        hidden: AnyArray,
        interpolator: Gd<Object>,
        gap: i64,
        on: bool,
        look: bool,
        replay: bool,
    ) {
        crate::calls::hit("GSSimNetUnsent.step");
        let k = &self.k;
        let now = if on { self.own_tick(&nets) } else { -1 };
        let oldest = now - gap;
        // The library's own tracks when it alone keeps them: no script call a player.
        let mut tracks =
            if !self.scripted && field::<bool>(&interpolator, &k[NATIVE_ONLY]) == Some(true) {
                field::<Gd<Object>>(&interpolator, &k[NATIVE]).unwrap_or(interpolator)
            } else {
                interpolator
            };
        let native = tracks
            .clone()
            .try_cast::<crate::interp::GSSimInterpolator>()
            .ok();
        let mut newest = |net_id: i64| -> i64 {
            if let Some(native) = &native {
                return native.bind().newest_tick(net_id);
            }
            tracks
                .call(&k[NEWEST_TICK], &[net_id.to_variant()])
                .try_to_relaxed::<i64>()
                .unwrap_or(-1)
        };
        let turned = replay != self.replayed;
        self.replayed = replay;
        // The caller's list is typed to its own script: changed by name, and only when somebody comes or goes.
        let list = hidden.to_variant();
        for i in (0..hidden.len()).rev() {
            let was = hidden.at(i).try_to::<Gd<Object>>().ok();
            let player = was
                .as_ref()
                .and_then(|w| field::<Gd<Object>>(w, &k[PLAYER]));
            let (Some(was), Some(mut player)) = (was, player) else {
                list.call(&k[REMOVE_AT], &[(i as i64).to_variant()]);
                continue;
            };
            if now < 0 || newest(self.net_id(&was)) >= oldest {
                list.call(&k[REMOVE_AT], &[(i as i64).to_variant()]);
                player.set(&k[UNSENT], &false.to_variant());
                player.set(&k[VISIBLE], &true.to_variant());
            } else if turned {
                player.set(&k[VISIBLE], &replay.to_variant());
            }
        }
        if !look || now < 0 {
            return;
        }
        for net in nets.values_array().iter_shared() {
            let Ok(other) = net.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(identity) = field::<Gd<Object>>(&other, &k[IDENTITY]) else {
                continue;
            };
            if field::<bool>(&identity, &k[PREDICTED]) == Some(true) {
                continue;
            }
            let Some(mut player) = field::<Gd<Object>>(&other, &k[PLAYER]) else {
                continue;
            };
            if field::<bool>(&player, &k[UNSENT]) == Some(true) {
                continue;
            }
            let at = newest(field::<i64>(&identity, &k[NET_ID]).unwrap_or(0));
            if at >= 0 && at < oldest {
                list.call(&k[APPEND], std::slice::from_ref(&net));
                player.set(&k[UNSENT], &true.to_variant());
                player.set(&k[VISIBLE], &replay.to_variant());
            }
        }
    }
}

impl GSSimNetUnsent {
    fn net_id(&self, net: &Gd<Object>) -> i64 {
        field::<Gd<Object>>(net, &self.k[IDENTITY])
            .and_then(|i| field::<i64>(&i, &self.k[NET_ID]))
            .unwrap_or(0)
    }

    /// The server tick of the predicted player's newest state, -1 without one.
    fn own_tick(&self, nets: &AnyDictionary) -> i64 {
        for net in nets.values_array().iter_shared() {
            let Ok(mine) = net.try_to::<Gd<Object>>() else {
                continue;
            };
            let predicted = field::<Gd<Object>>(&mine, &self.k[IDENTITY])
                .and_then(|i| field::<bool>(&i, &self.k[PREDICTED]));
            if predicted == Some(true) {
                return field::<i64>(&mine, &self.k[LAST_STATE_TICK]).unwrap_or(-1);
            }
        }
        -1
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetUnsentHost {}

pub(crate) fn configure(mut unsent: Gd<Object>, interpolator: Option<Gd<Object>>) {
    static INTERPOLATOR: crate::stock::Stock =
        crate::stock::Stock::new("gs_net_interpolator.gd", &["newest_tick"]);
    unsent.set("_native_for", &interpolator.to_variant());
    let mut native = GSSimNetUnsent::new_gd();
    native.bind_mut().scripted = interpolator
        .as_ref()
        .is_some_and(|host| !INTERPOLATOR.extends(host) || INTERPOLATOR.own(host) != 0);
    unsent.set("_native", &native.to_variant());
}

#[godot_api]
impl GSSimNetUnsentHost {
    #[func(gd_self)]
    fn replay(this: Gd<Self>, on: bool) {
        this.upcast::<Object>().set("_replay", &on.to_variant());
    }

    #[func(gd_self)]
    fn _make_native(this: Gd<Self>, interpolator: Option<Gd<Object>>) {
        configure(this.upcast(), interpolator);
    }
}
