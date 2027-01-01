//! game-zombie-zone's horde timers: mobs, specials, the brute and the panic event. What a due timer sends is the
//! native horde handles unless the game overrides that event.

use godot::prelude::*;

type Obj = Gd<Object>;

fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
}
fn num(of: &Obj, name: &str) -> f64 {
    real(&of.get(name))
}

/// The wait until the next one, drawn from the horde's own generator and shortened by a survival wave's intensity.
/// `squeeze` is how intensity counts: `None` leaves the draw alone.
fn draw(horde: &Obj, range: &str, squeeze: Option<fn(f64) -> f64>) -> f64 {
    let (Ok(mut rng), Ok(config)) = (
        horde.get("_rng").try_to::<Obj>(),
        horde.get("config").try_to::<Obj>(),
    ) else {
        return 0.0;
    };
    let low = config.get(format!("{range}_min").as_str());
    let high = config.get(format!("{range}_max").as_str());
    let drawn = real(&rng.call("randf_range", &[low, high]));
    match squeeze {
        Some(by) if horde.get("survival").booleanize() => {
            drawn * by(num(horde, "intensity").max(0.01))
        }
        _ => drawn,
    }
}

fn send_mob(horde: &mut Obj, panic: bool) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "senses"
    ))]
    {
        use crate::zz_horde_tick::ground;
        let size = ground::mob_size(horde);
        let size = if panic {
            (size as f64 * 0.7).max(4.) as i64
        } else {
            size
        };
        ground::mob(horde, size, &StringName::default());
    }
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "senses"
    )))]
    {
        let size = if panic {
            (real(&horde.call("_mob_size", &[])) * 0.7).max(4.) as i64
        } else {
            horde.call("_mob_size", &[]).to()
        };
        horde.call("spawn_mob", vslice![size]);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHordeRules {}

#[godot_api]
impl GSSimZzHordeRules {
    /// `ZzHorde._advance_mobs`.
    #[func]
    pub(crate) fn mobs(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeRules.mobs");
        let time = num(&horde, "_time");
        if time < num(&horde, "_next_mob") {
            return;
        }
        let wait = draw(
            &horde,
            "mob_interval",
            Some(|i| (1.0 / i).clamp(0.35, 1.0) * 0.6),
        );
        let next = time + wait / num(&horde, "mob_rate_scale").max(0.05);
        horde.set("_next_mob", &next.to_variant());
        send_mob(&mut horde, false);
    }

    /// `ZzHorde._advance_specials`; `_send_special` picks one when the cap has room.
    #[func]
    pub(crate) fn specials(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeRules.specials");
        let time = num(&horde, "_time");
        if time < num(&horde, "_next_special") {
            return;
        }
        let wait = draw(
            &horde,
            "special_interval",
            Some(|i| (1.0 / i.sqrt()).clamp(0.4, 1.0)),
        );
        let next = time + wait / num(&horde, "special_rate_scale").max(0.05);
        horde.set("_next_special", &next.to_variant());
        let Ok(config) = horde.get("config").try_to::<Obj>() else {
            return;
        };
        let cap =
            crate::zz_asks::specials_cap(&horde, &config) as f64 + num(&horde, "box_special_extra");
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        ))]
        if (crate::zz_horde_tick::spawns::alive(&mut horde, false) as f64) < cap {
            crate::zz_horde_tick::spawns::send_special(&mut horde);
        }
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        )))]
        if real(&horde.call("specials_alive", &[])) < cap {
            horde.call("_send_special", &[]);
        }
    }

    /// `ZzHorde._advance_brute`; `_send_brute` picks the boss or the brute.
    #[func]
    pub(crate) fn brute(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeRules.brute");
        let time = num(&horde, "_time");
        if time < num(&horde, "_next_brute") {
            return;
        }
        let mut gap = draw(&horde, "brute_interval", None);
        if horde.get("survival").booleanize() {
            gap *= 0.6;
        }
        horde.set("_next_brute", &(time + gap.max(30.0)).to_variant());
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        ))]
        crate::zz_horde_tick::spawns::send_brute(&mut horde);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        )))]
        horde.call("_send_brute", &[]);
    }

    /// `ZzHorde._advance_panic`.
    #[func]
    pub(crate) fn panic(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeRules.panic");
        let time = num(&horde, "_time");
        if time >= num(&horde, "_panic_until") || time < num(&horde, "_next_panic_mob") {
            return;
        }
        let Ok(mut rng) = horde.get("_rng").try_to::<Obj>() else {
            return;
        };
        let wait = real(&rng.call("randf_range", &[10.0.to_variant(), 16.0.to_variant()]));
        let next = time + wait / num(&horde, "mob_rate_scale").max(0.05);
        horde.set("_next_panic_mob", &next.to_variant());
        send_mob(&mut horde, true);
    }
}
