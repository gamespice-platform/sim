//! Common alerts are delayed by distance. A scream wakes the wider area
//! without the ordinary alert's random jitter, then queues its own mob.
use crate::any_dict::AnyPush as _;
use super::{GSSimZzHordeTick, Obj, dict, flag, ground, int, npc, num, obj};
use crate::{stock::Stock, zz::hazards::landing};
use godot::builtin::AnyArray;
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &["spread_alert", "scream", "survivor_position"],
);

fn queue(horde: &mut Obj, source: &Obj, who: &StringName, noise: Vector3, scream: bool) {
    let Some(config) = obj(horde, "config") else {
        return;
    };
    let radius = num(&config, "alert_radius") * if scream { 2. } else { 1. };
    let at = npc::position(source);
    let time = num(horde, "_time");
    let mut rng = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>().ok();
    let mut alerts = horde.get("_alerts").to::<AnyArray>();
    for other in landing::near(horde, at, radius) {
        if &other == source
            || obj(&other, "brain").is_none()
            || !obj(&other, "def").is_some_and(|def| def.get("id").stringify() == "common")
        {
            continue;
        }
        let gap = f64::from(npc::position(&other).distance_to(at));
        let when = if scream {
            time + 0.1 + gap * 0.03
        } else {
            let Some(rng) = rng.as_mut() else { return };
            time + 0.12 + gap * 0.05 + f64::from(rng.randf()) * 0.25
        };
        alerts.push(&varray![int(&other, "instance_id"), when, who, noise].to_variant());
    }
}

pub(crate) fn spread(horde: &mut Obj, source: &Obj, who: &StringName, noise: Vector3) {
    if !HORDE.extends(horde) || HORDE.own(horde) & 1 != 0 {
        horde.call("spread_alert", vslice![*source, *who, noise]);
        return;
    }
    queue(horde, source, who, noise, false);
}

pub(crate) fn scream(horde: &mut Obj, source: &Obj, victim: &StringName, size: i64) -> i64 {
    if !HORDE.extends(horde) || HORDE.own(horde) & 2 != 0 {
        return horde.call("scream", vslice![*source, *victim, size]).to();
    }
    if obj(horde, "spawner").is_none() || !npc::is_alive(source) {
        return 0;
    }
    let screams = (int(horde, "screams") + 1).to_variant();
    horde.set("screams", &screams);
    let noise = if HORDE.own(horde) & 4 != 0 {
        horde.call("survivor_position", vslice![*victim]).to()
    } else {
        dict(horde, "_survivors")
            .get(&victim.to_variant())
            .map(|v| crate::any_dict::element(&v))
            .filter(|facts| facts.get("alive").is_some_and(|v| v.booleanize()))
            .and_then(|facts| facts.get("position"))
            .map_or(Vector3::INF, |v| v.to())
    };
    queue(horde, source, victim, noise, true);
    let grown = if flag(horde, "survival") {
        (size as f64 * num(horde, "intensity")).round()
    } else {
        size as f64
    };
    ground::mob(
        horde,
        (grown * num(horde, "mob_size_scale")).round().max(0.) as i64,
        victim,
    )
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn spread_alert(mut horde: Obj, source: Option<Obj>, who: StringName, noise: Vector3) {
        let _entered = crate::stock::entered(&horde, "spread_alert");
        if let Some(source) = source {
            spread(&mut horde, &source, &who, noise)
        }
    }
    #[func]
    fn scream(mut horde: Obj, source: Option<Obj>, victim: StringName, size: i64) -> i64 {
        let _entered = crate::stock::entered(&horde, "scream");
        source.map_or(0, |source| scream(&mut horde, &source, &victim, size))
    }
}
