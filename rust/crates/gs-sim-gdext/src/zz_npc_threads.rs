//! The horde's worker counts and its detail dial, kept on the server's settings each tick. Script runs when the horde has
//! a new spawner to attach the dial to.

use godot::classes::Os;
use godot::prelude::*;

use crate::names::{alive, names, read, write};

/// `ZzHordeBase._forced_workers` before anybody asked for it.
const UNASKED: i64 = -2;

names! {
    Keys {
        game, horde, spawner, server, config, npc_lod, threads_npc, worker_threads, worker_threads_auto_max,
        path_workers, think_workers, forced = "_forced_workers", ask = "forced_npc_workers", attach = "attach_npc_lod"
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

pub(crate) fn follow(module: &mut Gd<Object>) {
    KEYS.with(|k| {
        let Some(mut horde) =
            alive::<Object>(module, &k.game).and_then(|game| alive::<Object>(&game, &k.horde))
        else {
            return;
        };
        let Some(mut spawner) = alive::<Object>(&horde, &k.spawner) else {
            return;
        };
        let config = alive::<Object>(module, &k.server)
            .and_then(|server| alive::<Object>(&server, &k.config));
        if let Some(workers) = config.and_then(|config| workers(k, &mut horde, &config)) {
            write(&mut spawner, &k.path_workers, workers);
            write(&mut spawner, &k.think_workers, workers);
        }
        let followed = alive::<Object>(module, &k.npc_lod)
            .and_then(|lod| alive::<Object>(&lod, &k.spawner))
            .is_some_and(|held| held == spawner);
        if !followed {
            module.call(&k.attach, &[spawner.to_variant()]);
        }
    });
}

/// The workers a test run forces, else `GSServerConfig.npc_workers`. `None` for a server without the setting.
fn workers(k: &Keys, horde: &mut Gd<Object>, config: &Gd<Object>) -> Option<i64> {
    let threads = config.get(&k.threads_npc).try_to::<bool>().ok()?;
    let mut forced = horde
        .get(&k.forced)
        .try_to_relaxed::<i64>()
        .unwrap_or(UNASKED);
    if forced == UNASKED {
        forced = horde.call(&k.ask, &[]).try_to_relaxed().unwrap_or(-1);
    }
    if forced >= 0 {
        return Some(forced);
    }
    if !threads {
        return Some(0);
    }
    let set = read::<i64>(config, &k.worker_threads);
    if set >= 0 {
        return Some(set);
    }
    let most = read::<i64>(config, &k.worker_threads_auto_max);
    let spare = (i64::from(Os::singleton().get_processor_count()) - 1).max(1);
    Some(if most > 0 { spare.min(most) } else { spare })
}
