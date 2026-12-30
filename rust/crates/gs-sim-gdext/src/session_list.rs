//! `GSServerRuntime.sessions` and `playing_sessions`, read from the server's own table.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// `GSClientSession.State.SPAWNED`.
const SPAWNED: i64 = 4;

/// Every client `server` holds, the one in its own process too.
pub(crate) fn all(server: &Gd<Object>) -> Vec<Gd<Object>> {
    let Ok(held) = server.get("_sessions").try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    held.values_array()
        .iter_shared()
        .filter_map(|session| session.try_to::<Gd<Object>>().ok())
        .collect()
}

/// Those past joining.
pub(crate) fn playing(server: &Gd<Object>) -> Vec<Gd<Object>> {
    let mut held = all(server);
    held.retain(|session| {
        session
            .get("state")
            .try_to::<i64>()
            .is_ok_and(|s| s == SPAWNED)
    });
    held
}
