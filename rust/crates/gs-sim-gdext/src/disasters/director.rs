//! `GSDisasterDirector`'s tick: the grace and the wait run down here, and the script is asked only to arm the wait and,
//! when it is over, to strike.

use super::GSSimDisasters;
use crate::any_dict;
use crate::names::{held, names, read, read_dict, write};
use crate::stock::Stock;
use godot::prelude::*;

names!(Keys {
    manager,
    authority,
    config,
    console = "_console",
    cvars = "_cvars",
    cvar_text = "_value",
    value,
    frequency,
    seeded = "_seeded",
    grace = "_grace",
    countdown = "_countdown",
    arm = "_arm",
    strike_due = "_strike_due",
    effective_frequency,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static MANAGER: Stock = Stock::new("gs_disaster_manager.gd", &["value"]);
static DIRECTOR: Stock = Stock::new("gs_disaster_director.gd", &["effective_frequency"]);

/// A console variable's text as the number `GSConVar.get_float` makes of it.
fn number(text: &str) -> Option<f64> {
    let plain = text
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'));
    plain.then(|| text.parse().ok()).flatten()
}

/// `GSConVar.get_bool`.
fn truth(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    number(&text).map_or_else(
        || matches!(text.as_str(), "true" | "yes" | "on" | "enabled"),
        |n| n != 0.0,
    )
}

/// Where `GSDisasterManager.value` finds a setting.
enum Setting {
    /// The console variable's text.
    Text(String),
    /// The config's value, or a manager's own answer.
    Value(Variant),
    Unset,
}

/// `GSDisasterManager.value`: the bound console's variable, else the config's. A manager that overrides `value`, and a
/// console that is not a `GSConsoleRegistry`, are asked.
fn setting(manager: &mut Gd<Object>, key: &str, fallback: Variant, k: &Keys) -> Setting {
    let console = held::<Object>(manager, &k.console);
    let cvars = console.as_ref().map(|c| c.get(&k.cvars));
    if MANAGER.own(manager) != 0 || cvars.as_ref().is_some_and(Variant::is_nil) {
        return Setting::Value(manager.call(&k.value, &[key.to_variant(), fallback]));
    }
    if let Some(console) = console {
        let known = any_dict::read(read_dict(&console, &k.cvars))
            .get(&format!("disaster_{key}").to_variant());
        let known = known.and_then(|cvar| cvar.try_to::<Gd<Object>>().ok());
        if let Some(cvar) = known {
            return Setting::Text(read::<GString>(&cvar, &k.cvar_text).to_string());
        }
    }
    match held::<Object>(manager, &k.config).map(|config| config.get(key)) {
        Some(value) if !value.is_nil() => Setting::Value(value),
        _ => Setting::Unset,
    }
}

/// `GSDisasterManager.value` of a number.
pub(super) fn amount(manager: &mut Gd<Object>, key: &str, fallback: f64) -> f64 {
    KEYS.with(|k| match setting(manager, key, fallback.to_variant(), k) {
        Setting::Text(text) => number(&text).unwrap_or_default(),
        Setting::Value(value) => value.try_to_relaxed().unwrap_or(fallback),
        Setting::Unset => fallback,
    })
}

/// `GSDisasterManager.value` of a switch.
pub(super) fn switch(manager: &mut Gd<Object>, key: &str, fallback: bool) -> bool {
    KEYS.with(|k| match setting(manager, key, fallback.to_variant(), k) {
        Setting::Text(text) => truth(&text),
        Setting::Value(value) => value.booleanize(),
        Setting::Unset => fallback,
    })
}

/// `GSDisasterDirector.effective_frequency`.
fn frequency(director: &Gd<Object>, k: &Keys) -> f64 {
    let own = read::<f64>(director, &k.frequency).max(0.0);
    let Some(mut manager) = held::<Object>(director, &k.manager) else {
        return own;
    };
    let set = match setting(&mut manager, "director_frequency", 1.0.to_variant(), k) {
        Setting::Text(text) => number(&text).unwrap_or_default(),
        Setting::Value(value) => value.try_to_relaxed().unwrap_or(1.0),
        Setting::Unset => 1.0,
    };
    own * set.max(0.0)
}

#[godot_api(secondary)]
impl GSSimDisasters {
    /// `GSDisasterDirector.step`. It holds no borrow, since what the script starts may come back here.
    #[func]
    pub(crate) fn director_step(mut director: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimDisasters.director_step");
        KEYS.with(|k| {
            let Some(mut manager) = held::<Object>(&director, &k.manager) else {
                return;
            };
            if !read::<bool>(&manager, &k.authority) {
                return;
            }
            let on = match setting(&mut manager, "director_enabled", true.to_variant(), k) {
                Setting::Text(text) => truth(&text),
                Setting::Value(value) => value.booleanize(),
                Setting::Unset => true,
            };
            if !on {
                return;
            }
            let waiting: f64 = read(&director, &k.countdown);
            if waiting < 0.0
                || read::<f64>(&director, &k.grace) < 0.0
                || !read::<bool>(&director, &k.seeded)
            {
                director.call(&k.arm, &[]);
            }
            if waiting < 0.0 {
                return;
            }
            let grace: f64 = read(&director, &k.grace);
            if grace > 0.0 {
                write(&mut director, &k.grace, (grace - delta).max(0.0));
                return;
            }
            let often = if DIRECTOR.own(&director) != 0 {
                director
                    .call(&k.effective_frequency, &[])
                    .try_to_relaxed()
                    .unwrap_or_default()
            } else {
                frequency(&director, k)
            };
            let left = waiting - delta * often;
            write(&mut director, &k.countdown, left);
            if often > 0.0 && left <= 0.0 {
                director.call(&k.strike_due, &[often.to_variant()]);
            }
        });
    }

    /// `GSDisasterDirector.effective_frequency`: its own times the `director_frequency` setting, never negative.
    #[func]
    fn director_frequency(director: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimDisasters.director_frequency");
        KEYS.with(|k| frequency(&director, k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_console_text_reads_as_the_console_reads_it() {
        assert!(truth(" On "));
        assert!(truth("0.5"));
        assert!(!truth("0"));
        assert!(!truth("nan"));
        assert_eq!(number("inf"), None);
        assert_eq!(number("2.5"), Some(2.5));
    }
}
