//! Builds and reads `GSWeaponOutcome` for the native arsenal code.

use crate::names::{names, read, write};
use godot::builtin::AnyArray;
use godot::prelude::*;

names!(Keys {
    used,
    refusal,
    written,
    shots,
    spawns,
    events,
    new,
    _idle_out,
    _outcome_class
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// A new outcome that did nothing, with the reason a use was refused.
///
/// # Panics
/// Never: a script class that does not make one is logged and answers `None`.
pub(crate) fn nothing(class: &Gd<Object>, reason: &str) -> Option<Gd<Object>> {
    KEYS.with(|k| {
        let made = class.clone().call(&k.new, &[]).try_to::<Gd<Object>>();
        let Ok(mut out) = made else {
            godot_error!("gs-sim: GSWeaponOutcome.new() made no object");
            return None;
        };
        if !reason.is_empty() {
            write(&mut out, &k.refusal, GString::from(reason));
        }
        Some(out)
    })
}

/// Whether nobody has written to the empty outcome an arsenal hands out again.
fn untouched(out: &Gd<Object>, k: &Keys) -> bool {
    let empty = |name: &StringName| {
        out.get(name)
            .try_to::<AnyArray>()
            .is_ok_and(|a| a.is_empty())
    };
    !read::<bool>(out, &k.written) && empty(&k.shots) && empty(&k.spawns) && empty(&k.events)
}

/// The arsenal's empty outcome: one per arsenal, read before its next tick; replaced once a caller wrote to it.
pub(crate) fn idle(arsenal: &mut Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| {
        if let Some(out) = crate::names::held::<Object>(arsenal, &k._idle_out)
            && untouched(&out, k)
        {
            return Some(out);
        }
        let mut out = nothing(&class_of(arsenal)?, "")?;
        write(&mut out, &k.written, false);
        write(arsenal, &k._idle_out, out.clone());
        Some(out)
    })
}

/// A refusal with its reason.
pub(crate) fn refused(arsenal: &Gd<Object>, reason: &str) -> Option<Gd<Object>> {
    nothing(&class_of(arsenal)?, reason)
}

/// The `GSWeaponOutcome` script, as the arsenal holds it.
fn class_of(arsenal: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| crate::names::held::<Object>(arsenal, &k._outcome_class))
}

/// Whether an outcome was a use, and why not.
pub(crate) fn verdict(out: &Gd<Object>) -> (bool, bool) {
    KEYS.with(|k| {
        (
            read::<bool>(out, &k.used),
            !read::<GString>(out, &k.refusal).is_empty(),
        )
    })
}
