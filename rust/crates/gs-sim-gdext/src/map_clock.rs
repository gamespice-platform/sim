//! `GSSimMapClock`: a map's time limit, counted down once a tick (`GSMapSession.advance`, `GSMapTimeLimit.advance`).
//! The script hears only of the warning and of the end.

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapClock {}

/// One tick of the time limit of `session`; nothing while its server hibernates.
pub(crate) fn advance(session: &Gd<Object>, delta: f64) {
    if session.get("hibernating").booleanize() {
        return;
    }
    let limit = session.get("time_limit").try_to::<Option<Gd<Object>>>();
    if let Ok(Some(mut limit)) = limit {
        count_down(&mut limit, delta);
    }
}

fn real(limit: &Gd<Object>, name: &str) -> f64 {
    limit.get(name).try_to_relaxed().unwrap_or(0.0)
}

fn count_down(limit: &mut Gd<Object>, delta: f64) {
    if !limit.get("running").booleanize() || limit.get("_expired").booleanize() {
        return;
    }
    let left = (real(limit, "remaining") - delta).max(0.0);
    limit.set("remaining", &left.to_variant());
    let warn_at = real(limit, "warn_at");
    if warn_at > 0.0 && left <= warn_at && !limit.get("_warned").booleanize() {
        limit.set("_warned", &true.to_variant());
        limit.emit_signal("warning", &[left.to_variant()]);
    }
    // Read again: who heard the warning may have extended the map.
    if real(limit, "remaining") <= 0.0 {
        limit.call("_fire", &[StringName::from("time").to_variant()]);
    }
}

#[godot_api]
impl GSSimMapClock {
    /// `GSMapSession.advance`.
    #[func]
    fn advance(&self, session: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimMapClock.advance");
        advance(&session, delta);
    }

    /// `GSMapTimeLimit.advance`.
    #[func]
    fn count_down(&self, mut limit: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimMapClock.count_down");
        count_down(&mut limit, delta);
    }
}
