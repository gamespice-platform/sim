//! The schedule is indexed by the simulation tick. Weight draws and the
//! quake's directions advance their own streams, separately from the clock.
use super::game::{Obj, SURVIVAL, flag, int};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

static WORLD: Stock = Stock::new(
    "sc_game.gd",
    &["_may_roll_mid_round", "_advance_quake", "_on_specials_over"],
);
static STREAM: Stock = Stock::new(
    "gs_random_stream.gd",
    &[
        "next_unit",
        "next_range_f",
        "next_range_i",
        "next_weighted",
        "chance_at",
        "unit_at",
    ],
);
pub(super) fn stream(game: &Obj, name: &str) -> Option<Obj> {
    let mut random = obj(game, "random")?;
    let key = StringName::from(name);
    if let Some(hit) = random.get("_cache").to::<VarDictionary>().get(&key) {
        return hit.try_to().ok();
    }
    random.call("stream", vslice![key]).try_to().ok()
}

fn unit(stream: &mut Obj) -> f64 {
    if STREAM.own(stream) & 1 != 0 || !STREAM.extends(stream) {
        stream.call("next_unit", &[]).to()
    } else {
        crate::random::next_unit(stream)
    }
}

pub(super) fn range(stream: &mut Obj, lo: f64, hi: f64) -> f64 {
    if STREAM.own(stream) & 2 != 0 || !STREAM.extends(stream) {
        stream.call("next_range_f", vslice![lo, hi]).to()
    } else {
        lo + unit(stream) * (hi - lo)
    }
}

pub(super) fn index(stream: &mut Obj, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    if STREAM.own(stream) & 4 != 0 || !STREAM.extends(stream) {
        return stream
            .call("next_range_i", vslice![0i64, (n - 1) as i64])
            .to::<i64>() as usize
            % n;
    }
    (unit(stream) * n as f64) as usize % n
}

pub(super) fn weighted(stream: &mut Obj, weights: &[f32]) -> usize {
    let total = weights.iter().map(|w| f64::from(*w).max(0.)).sum::<f64>();
    if total <= 0.0 {
        return 0;
    }
    if STREAM.own(stream) & 8 != 0 || !STREAM.extends(stream) {
        return stream
            .call("next_weighted", vslice![PackedFloat32Array::from(weights)])
            .to::<i64>()
            .clamp(0, weights.len() as i64 - 1) as usize;
    }
    let mut roll = unit(stream) * total;
    let mut last = 0;
    for (i, weight) in weights.iter().enumerate() {
        if *weight <= 0.0 {
            continue;
        }
        last = i;
        roll -= f64::from(*weight);
        if roll <= 0.0 {
            break;
        }
    }
    last
}

fn roll(game: &Obj) -> bool {
    let Some(config) = obj(game, "config") else {
        return false;
    };
    if !flag(&config, "specials_enabled")
        || !flag(&config, "specials_mid_round")
        || int(game, "phase") != SURVIVAL
    {
        return false;
    }
    let Some(mut stream) = stream(game, "special_clock") else {
        return false;
    };
    let rate = num(game, "tick_rate");
    let tick = int(game, "_tick");
    let since = tick - int(game, "_last_special_tick").max(0);
    let mean = (num(&config, "special_mean_gap").max(1.0) * rate) as i64;
    let gap = (num(&config, "special_min_gap").max(1.0) * rate) as i64;
    let ramp = (12.0 * rate) as i64;
    if mean <= 0 || since < gap {
        return false;
    }
    let p = 1.0 / (mean as f64 - gap as f64 - ramp as f64 * 0.5).max(1.0);
    let p = p * ((since - gap) as f64 / ramp.max(1) as f64).clamp(0., 1.);
    if p <= 0.0 {
        return false;
    }
    if STREAM.own(&stream) & 48 != 0 || !STREAM.extends(&stream) {
        return stream.call("chance_at", vslice![tick, p]).booleanize();
    }
    crate::random::unit_at(int(&stream, "_key") as u64, tick) < p
}

fn pick(game: &Obj, config: &Obj) -> Option<Obj> {
    let mut rng = stream(game, "specials")?;
    let names = config.get("special_ids").to::<PackedStringArray>();
    let all = game
        .get("_specials")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .collect::<Vec<_>>();
    let mut pool = all
        .iter()
        .filter(|special| {
            names.is_empty() || names.as_slice().contains(&special.get("id").stringify())
        })
        .collect::<Vec<_>>();
    if pool.is_empty() {
        pool.extend(&all);
    }
    let weights = pool
        .iter()
        .map(|s| num(s, "weight").max(0.) as f32)
        .collect::<Vec<_>>();
    pool.get(weighted(&mut rng, &weights)).map(|s| (*s).clone())
}

fn quake(game: &mut Obj) {
    let Some(active) = obj(game, "active") else {
        return;
    };
    let strength = num(&active, "quake");
    if strength <= 0.0 {
        game.set("_since_quake", &0.0f64.to_variant());
        return;
    }
    if num(game, "_since_quake") < num(&active, "quake_interval") {
        return;
    }
    game.set("_since_quake", &0.0f64.to_variant());
    let (Some(mut platforms), Some(mut rng)) = (obj(game, "platforms"), stream(game, "quake"))
    else {
        return;
    };
    static FIELD: Stock = Stock::new("sc_platforms_physics.gd", &["shake_all"]);
    if FIELD.own(&platforms) != 0 {
        platforms.call("shake_all", vslice![rng, strength]);
    } else {
        shake(&platforms, &mut rng, strength)
    }
}

fn shake(platforms: &Obj, stream: &mut Obj, strength: f64) {
    for value in platforms.get("decks").to::<AnyArray>().iter_shared() {
        let Ok(mut deck) = value.try_to::<Obj>() else {
            continue;
        };
        if int(&deck, "state") != 0 {
            continue;
        }
        let angle = range(stream, 0., std::f64::consts::TAU);
        let push = Vector2::new(angle.cos() as f32, angle.sin() as f32) * strength as f32;
        let lean = deck.get("lean_velocity").to::<Vector2>() + push;
        deck.set("lean_velocity", &lean.to_variant());
    }
}

fn advance_quake(game: &mut Obj, delta: f64) {
    let since = num(game, "_since_quake") + delta;
    game.set("_since_quake", &since.to_variant());
    quake(game);
}

pub(super) fn advance(game: &mut Obj, delta: f64) {
    let mut until = game.get("_special_until").to::<VarDictionary>();
    let over = super::world::side_rules(game).map_or_else(VarArray::new, |rules| {
        rules
            .bind()
            .run_out(until.clone().upcast_any_dictionary(), delta)
    });
    let mut changed = !over.is_empty();
    let own = WORLD.own(game);
    if changed {
        if own & 4 != 0 {
            game.call("_on_specials_over", vslice![over]);
        } else {
            let specials = game.get("_specials").to::<AnyArray>();
            for id in over.iter_shared() {
                let name = specials
                    .iter_shared()
                    .filter_map(|v| v.try_to::<Obj>().ok())
                    .find(|s| s.get("id") == id)
                    .map(|s| s.get("display_name").stringify())
                    .unwrap_or_default();
                game.emit_signal("special_changed", vslice![id, false, name]);
            }
        }
    }
    let due = if own & 1 != 0 {
        game.call("_may_roll_mid_round", &[]).booleanize()
    } else {
        roll(game)
    };
    if due
        && let Some(config) = obj(game, "config")
        && let Some(special) = pick(game, &config)
    {
        let id = special.get("id");
        if !until.contains_key(&id) && id != game.get("_round_special") {
            until.set(&id, &config.get("special_seconds"));
            let last_special_tick = game.get("_tick");
            game.set("_last_special_tick", &last_special_tick);
            changed = true;
            game.emit_signal(
                "special_changed",
                &[id, true.to_variant(), special.get("blurb")],
            );
        }
    }
    if changed {
        game.call("_refold", &[]);
    }
    if own & 2 != 0 {
        game.call("_advance_quake", vslice![delta]);
    } else {
        advance_quake(game, delta)
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn specials(mut game: Obj, delta: f64) {
        advance(&mut game, delta)
    }
    #[func]
    fn roll_special(game: Obj) -> bool {
        roll(&game)
    }
    #[func]
    fn quake(mut game: Obj, delta: f64) {
        advance_quake(&mut game, delta)
    }
    #[func]
    fn shake_decks(platforms: Obj, mut stream: Obj, strength: f64) {
        shake(&platforms, &mut stream, strength)
    }
}
