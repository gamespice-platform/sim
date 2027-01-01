//! Whether any floor weapon is near enough for a player's keys to matter, so the drops' script is asked only when one is
//! (`GSWeaponDrops.take_for` and `prompt_for` start with this same test).

use godot::classes::Engine;
use godot::prelude::*;

use crate::names::{alive, names, read, read_dict, write};
use crate::stock::Stock;

names!(Keys {
    rules,
    allow_pickup,
    _rows,
    _entries,
    _revision,
    _revision_frame,
    drop_pickup_radius,
    pickup_radius,
    drop_use_radius,
    use_radius,
    players_in_reach,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static DROPS: Stock = Stock::new(
    "gs_weapon_drops.gd",
    &[
        "take_for",
        "prompt_for",
        "any_in_reach",
        "revision",
        "active_count",
        "players_in_reach",
    ],
);

static RULES: Stock = Stock::new(
    "gs_weapon_drop_rules.gd",
    &["pickup_radius_for", "use_radius_for", "resolve"],
);

/// `GSWeaponDropsClock.REACH_PAD`.
const REACH_PAD: f64 = 0.001;

/// `GSWeaponDropRules._class_float`: the class's own radius when it sets a number of 0 or more, else the rules'. `None`
/// for a value only the script can judge.
fn radius(rules: &Gd<Object>, class: &Variant, walk: bool, k: &Keys) -> Option<f64> {
    let (own, base) = if walk {
        (&k.drop_pickup_radius, &k.pickup_radius)
    } else {
        (&k.drop_use_radius, &k.use_radius)
    };
    if !class.is_nil() {
        let own = class.try_to::<Gd<Object>>().ok()?.get(own);
        let own = match own.get_type() {
            VariantType::NIL | VariantType::BOOL => None,
            VariantType::INT | VariantType::FLOAT => Some(crate::game_frame::float(&own)),
            _ => return None,
        };
        if let Some(own) = own.filter(|own| *own >= 0.0) {
            return Some(own);
        }
    }
    Some(read(rules, base))
}

/// `GSWeaponDropsClock.revision`: counts up once a physics frame while any drop moves.
#[cfg(feature = "weapon")]
fn revision(drops: &mut Gd<Object>, rows: &Gd<crate::drop_clock::GSSimDropClock>, k: &Keys) -> i64 {
    let frame = Engine::singleton().get_physics_frames() as i64;
    let mut now: i64 = read(drops, &k._revision);
    if read::<i64>(drops, &k._revision_frame) != frame {
        write(drops, &k._revision_frame, frame);
        if rows.bind().active() > 0 {
            now += 1;
            write(drops, &k._revision, now);
        }
    }
    now
}

/// The stock `revision`, whatever the layer's class overrides.
#[cfg(feature = "weapon")]
pub(crate) fn stock_revision(
    drops: &mut Gd<Object>,
    rows: &Gd<crate::drop_clock::GSSimDropClock>,
) -> i64 {
    KEYS.with(|k| revision(drops, rows, k))
}

#[cfg(feature = "weapon")]
pub(crate) fn current_revision(
    drops: &mut Gd<Object>,
    rows: &Gd<crate::drop_clock::GSSimDropClock>,
) -> i64 {
    static CLOCK: crate::stock::Stock =
        crate::stock::Stock::new("gs_weapon_drops_clock.gd", &["revision"]);
    if CLOCK.extends(drops) && CLOCK.own(drops) == 0 {
        KEYS.with(|k| revision(drops, rows, k))
    } else {
        drops.call("revision", &[]).try_to_relaxed().unwrap_or(-1)
    }
}

/// Whether the script has to be asked about a drop near `at`, for a player of class `class`: one may be in reach, or a
/// game's own class answers it. `walk` for walking over it, else for the use key.
pub(crate) fn may_reach(drops: &Gd<Object>, at: Vector3, class: &Variant, walk: bool) -> bool {
    KEYS.with(|k| {
        if !DROPS.extends(drops) || DROPS.own(drops) != 0 {
            return true;
        }
        let Some(rules) = alive::<Object>(drops, &k.rules) else {
            return true;
        };
        if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
            return true;
        }
        if !read::<bool>(&rules, &k.allow_pickup) || read_dict(drops, &k._entries).is_empty() {
            return false;
        }
        #[cfg(feature = "weapon")]
        let (Some(radius), Some(mut rows)) = (
            radius(&rules, class, walk, k),
            alive::<crate::drop_clock::GSSimDropClock>(drops, &k._rows),
        ) else {
            return true;
        };
        #[cfg(feature = "weapon")]
        {
            let revision = revision(&mut drops.clone(), &rows, k);
            return rows.bind_mut().any_within(at, radius + REACH_PAD, revision);
        }
        #[cfg(not(feature = "weapon"))]
        true
    })
}

#[cfg(feature = "weapon")]
pub(crate) fn radius_for(rules: &Gd<Object>, class: &Variant, walk: bool) -> f64 {
    if RULES.extends(rules)
        && RULES.own(rules) == 0
        && let Some(radius) = KEYS.with(|k| radius(rules, class, walk, k))
    {
        return radius;
    }
    let method = if walk {
        "pickup_radius_for"
    } else {
        "use_radius_for"
    };
    rules.clone().call(method, std::slice::from_ref(class)).to()
}

#[cfg(feature = "weapon")]
pub(crate) fn players_in_reach(
    drops: &mut Gd<Object>,
    rules: &Gd<Object>,
    players: godot::builtin::AnyDictionary,
    lift: f64,
) -> godot::builtin::AnyArray {
    let radius = radius_for(rules, &Variant::nil(), true);
    players_within(drops, players, lift, radius)
}

/// The players with a drop within `radius` of the point `lift` over their feet.
#[cfg(feature = "weapon")]
pub(crate) fn players_within(
    drops: &mut Gd<Object>,
    players: godot::builtin::AnyDictionary,
    lift: f64,
    radius: f64,
) -> godot::builtin::AnyArray {
    KEYS.with(|k| {
        if DROPS.extends(drops)
            && DROPS.own(drops) == 0
            && let Some(mut rows) = alive::<crate::drop_clock::GSSimDropClock>(drops, &k._rows)
        {
            let rev = revision(drops, &rows, k);
            return rows
                .bind_mut()
                .players_within(players, lift, radius + REACH_PAD, rev)
                .to_variant()
                .to();
        }
        drops
            .call(&k.players_in_reach, vslice![players, lift, radius])
            .to()
    })
}
