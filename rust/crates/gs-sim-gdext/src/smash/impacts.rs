//! Landing impulse goes to the platform before the prop and neighbouring players.
//! A bridge sends its leverage to the standing supports under its lips.
use super::game::{GAME, Obj, flag, int};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

static FIELD: Stock = Stock::new(
    "sc_platforms.gd",
    &["index_at", "is_on", "report_impact", "_collapse"],
);

fn support(deck: &mut Obj, arm: Vector2, impulse: f64, config: &Obj) {
    let inertia = num(config, "platform_inertia");
    let torque = arm * (impulse * num(config, "platform_impact_gain") / inertia.max(1.0)) as f32;
    let lean = deck.get("lean_velocity").to::<Vector2>() + torque;
    deck.set("lean_velocity", &lean.to_variant());
    let sink = num(deck, "sink_velocity") - impulse / (inertia * 4.0).max(1.0);
    deck.set("sink_velocity", &sink.to_variant());
}

fn report(field: &mut Obj, index: i64, kilos: f64, speed: f64, at: Vector3) -> i64 {
    let decks = field.get("decks").to::<AnyArray>();
    let Some(mut deck) = decks
        .get(index as usize)
        .and_then(|d| d.try_to::<Obj>().ok())
    else {
        return 0;
    };
    let Some(config) = obj(field, "config") else {
        return 0;
    };
    let impulse = kilos.abs() * speed.abs();
    if int(&deck, "state") != 0 || impulse <= 0.0 {
        return 0;
    }
    let centre = deck.get("centre").to::<Vector3>();
    let mut offset = Vector2::new(at.x - centre.x, at.z - centre.z);
    let minimum = num(&deck, "half") as f32 * 0.25;
    if offset.length() < minimum {
        offset = if offset.length() > 0.01 {
            offset.normalized()
        } else {
            Vector2::RIGHT
        } * minimum;
    }
    let ends = deck.get("supports").to::<Vector2i>();
    if flag(&deck, "is_bridge") && ends.x >= 0 && ends.y >= 0 {
        let lips = deck.get("lips").to::<Vector2>();
        let length = lips.y - lips.x;
        let share = if length.abs() > 0.001 {
            f64::from((at.z - lips.x) / length).clamp(0., 1.)
        } else {
            0.5
        };
        for (end, z, weight) in [(ends.x, lips.x, 1.0 - share), (ends.y, lips.y, share)] {
            let Some(mut footing) = decks.get(end as usize).and_then(|d| d.try_to::<Obj>().ok())
            else {
                continue;
            };
            if int(&footing, "state") != 0 {
                continue;
            }
            let centre = footing.get("centre").to::<Vector3>();
            support(
                &mut footing,
                Vector2::new(at.x - centre.x, z - centre.z),
                impulse * weight,
                &config,
            );
        }
    } else {
        support(&mut deck, offset, impulse, &config)
    }
    let outcome = if impulse >= num(&config, "platform_shatter_impulse") {
        3i64
    } else {
        let health = num(&deck, "health") - impulse / num(&config, "platform_toughness").max(1.0);
        deck.set("health", &health.to_variant());
        if health <= 0.0 { 2 } else { 1 }
    };
    field.emit_signal("struck", vslice![index, at, impulse, outcome]);
    if outcome >= 2 {
        let why = StringName::from(if outcome == 3 { "shattered" } else { "broken" });
        field.call("_collapse", vslice![index, deck, why]);
    }
    outcome
}

fn platform(field: &mut Obj, at: Vector3) -> Option<i64> {
    let own = FIELD.own(field);
    let decks = field.get("decks").to::<AnyArray>();
    let index = if own & 1 != 0 {
        field.call("index_at", vslice![at.x, at.z]).to::<i64>()
    } else {
        decks.iter_shared().enumerate().find_map(|(i, d)| {
            let deck = d.try_to::<Obj>().ok()?;
            if int(&deck, "state") == 2 {
                return None;
            }
            let centre = deck.get("centre").to::<Vector3>();
            let mut size = deck.get("footprint").to::<Vector2>();
            if size.x < 0.0 {
                size = field.call("_footprint", vslice![deck]).to();
            }
            ((at.x - centre.x).abs() <= size.x && (at.z - centre.z).abs() <= size.y)
                .then_some(i as i64)
        })?
    };
    if index < 0 {
        return None;
    }
    if own & 2 != 0 {
        return field
            .call("is_on", vslice![index, at, 2.2])
            .booleanize()
            .then_some(index);
    }
    let deck = decks.get(index as usize)?.try_to::<Obj>().ok()?;
    let centre = deck.get("centre").to::<Vector3>();
    let lean = deck.get("lean").to::<Vector2>();
    let surface = centre.y + num(&deck, "sink") as f32
        - lean.x.sin() * (at.x - centre.x)
        - lean.y.sin() * (at.z - centre.z);
    (at.y >= surface - 0.6 && at.y <= surface + 2.2).then_some(index)
}

pub(super) fn land(game: &mut Obj, prop: &Obj, at: Vector3, speed: f64) {
    let Some(def) = obj(prop, "def") else { return };
    let mass = num(&def, "mass");
    if let Some(mut field) = obj(game, "platforms")
        && let Some(index) = platform(&mut field, at)
    {
        let outcome = if FIELD.own(&field) & 4 != 0 {
            field
                .call("report_impact", vslice![index, mass, speed, at])
                .to::<i64>()
        } else {
            report(&mut field, index, mass, speed, at)
        };
        if outcome == 0 {
            return;
        }
    }
    if let Some(mut damage) = obj(game, "prop_damage") {
        let threshold = num(&def, "break_impact_speed");
        static DAMAGE: Stock = Stock::new("gs_prop_damage.gd", &["impact"]);
        if !DAMAGE.extends(&damage)
            || DAMAGE.own(&damage) != 0
            || threshold > 0.0 && speed >= threshold
        {
            damage.call(
                "impact",
                vslice![int(prop, "instance_id"), speed, StringName::from("world")],
            );
        }
    }
    if GAME.own(game) & (1 << 17) != 0 {
        game.call("_crush_nearby", vslice![at, mass * speed]);
    } else {
        super::world::crush(game, at, mass * speed)
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn report_impact(mut field: Obj, index: i64, kilos: f64, speed: f64, at: Vector3) -> i64 {
        report(&mut field, index, kilos, speed, at)
    }
    #[func]
    fn land(mut game: Obj, prop: Obj, at: Vector3, speed: f64) {
        land(&mut game, &prop, at, speed)
    }
}
