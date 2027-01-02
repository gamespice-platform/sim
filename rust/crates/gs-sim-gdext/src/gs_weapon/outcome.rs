//! `GSWeaponOutcome`'s fields, and what builds and reads one for the native arsenal code.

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

/// What `GSWeaponOutcome` extends: its plain fields, whose every write is noted in `written`. The arrays are the
/// script's own (their element types are scripts) and are judged by whether they hold anything.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponOutcome {
    /// What kind of use this was: a `KIND_*` constant, or a game's own.
    #[var(set = set_kind)]
    #[init(val = StringName::from("none"))]
    kind: StringName,
    /// Whether the use happened at all.
    ///
    /// False is not an error: a melee swing that reached nothing, a repair tool aimed at full health and a bow released
    /// below its minimum draw are all ordinary refusals. The arsenal charges no ammunition and starts no cooldown for one.
    #[var(set = set_used)]
    #[init(val = false)]
    used: bool,
    /// Why it did not happen, for a console and a bug report. Never shown to a player raw.
    #[var(set = set_refusal)]
    #[init(val = GString::new())]
    refusal: GString,
    /// Ammunition actually consumed. Negative means "whatever the definition says".
    ///
    /// A behaviour overrides it where a use costs a variable amount: a charged shot that spends its whole magazine, a
    /// burst that fired only two of three before running dry.
    #[var(set = set_ammo_used)]
    #[init(val = -1)]
    ammo_used: i64,
    /// Ticks before the next use. Negative means "whatever the definition says".
    ///
    /// A behaviour overrides it for a weapon whose cadence depends on what it just did, which is most melee weapons and
    /// every charged one.
    ///
    /// Counted in the definition's ticks (`GSWeaponDef.authored_tick_rate`), like the `GSWeaponDef.use_interval_ticks` it
    /// stands in for: the arsenal scales it to the running rate, so a behaviour sets it from its own tuning and never
    /// converts.
    #[var(set = set_cooldown_ticks)]
    #[init(val = -1)]
    cooldown_ticks: i64,
    /// Pitch and yaw kick in degrees, for the game to apply to its own camera.
    ///
    /// A value, not an action. It is computed here and applied by whoever owns the camera, which is what lets one
    /// behaviour serve a first-person rig, a third-person one, a bot with no camera at all and a headless suite.
    #[var(set = set_recoil)]
    #[init(val = Vector2::ZERO)]
    recoil: Vector2,
    /// Fraction of the kick shed per second, or -1 for the view's own default.
    #[var(set = set_recoil_recovery)]
    #[init(val = -1.0)]
    recoil_recovery: f64,
    /// Whether `recoil`'s yaw already carries its sign (a recoil pattern), so the view must not alternate it.
    #[var(set = set_recoil_signed)]
    #[init(val = false)]
    recoil_signed: bool,
    /// Set by every write to a field above, an equal value too, so that a holder that cleared it can tell with one
    /// read that a reused outcome was written to (API 72).
    #[var]
    written: bool,
}

#[godot_api]
impl GSSimWeaponOutcome {
    /// Adds a shot and returns it, so a behaviour can fill it in place.
    #[func(gd_self)]
    fn add_shot(this: Gd<Self>, shot: Variant) -> Variant {
        crate::calls::hit("GSSimWeaponOutcome.add_shot");
        this.get("shots")
            .call("append", std::slice::from_ref(&shot));
        shot
    }

    #[func]
    fn set_kind(&mut self, value: StringName) {
        crate::calls::hit("GSSimWeaponOutcome.set_kind");
        self.kind = value;
        self.written = true;
    }

    #[func]
    fn set_used(&mut self, value: bool) {
        crate::calls::hit("GSSimWeaponOutcome.set_used");
        self.used = value;
        self.written = true;
    }

    #[func]
    fn set_refusal(&mut self, value: GString) {
        crate::calls::hit("GSSimWeaponOutcome.set_refusal");
        self.refusal = value;
        self.written = true;
    }

    #[func]
    fn set_ammo_used(&mut self, value: i64) {
        crate::calls::hit("GSSimWeaponOutcome.set_ammo_used");
        self.ammo_used = value;
        self.written = true;
    }

    #[func]
    fn set_cooldown_ticks(&mut self, value: i64) {
        crate::calls::hit("GSSimWeaponOutcome.set_cooldown_ticks");
        self.cooldown_ticks = value;
        self.written = true;
    }

    #[func]
    fn set_recoil(&mut self, value: Vector2) {
        crate::calls::hit("GSSimWeaponOutcome.set_recoil");
        self.recoil = value;
        self.written = true;
    }

    #[func]
    fn set_recoil_recovery(&mut self, value: f64) {
        crate::calls::hit("GSSimWeaponOutcome.set_recoil_recovery");
        self.recoil_recovery = value;
        self.written = true;
    }

    #[func]
    fn set_recoil_signed(&mut self, value: bool) {
        crate::calls::hit("GSSimWeaponOutcome.set_recoil_signed");
        self.recoil_signed = value;
        self.written = true;
    }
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

/// Whether nobody has written to the empty outcome an arsenal hands out again: no field set, no array filled.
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
