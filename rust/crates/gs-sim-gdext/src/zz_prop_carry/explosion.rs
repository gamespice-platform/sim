//! A blast throws the crate and toy bodies, using each crate's own force
//! without writing temporary masses into the shared prop definitions.
use super::*;
use crate::zz_shot_hits::props;

static CRATES: Stock = Stock::new("zz_crates.gd", &["blast", "_ready"]);
static BOX: Stock = Stock::new("gs_prop_toy_box.gd", &["blast"]);

fn blast(box_: &mut Obj, at: Vector3, radius: f64, speed: f64, scales: &[(Obj, f64)]) {
    if !BOX.extends(box_) || BOX.own(box_) != 0 {
        box_.call("blast", vslice![at, radius, speed]);
        return;
    }
    if !flag(box_, "authoritative")
        || !obj(box_, "rules").is_some_and(|rules| flag(&rules, "enabled"))
    {
        return;
    }
    let sight = box_.get("blast_sight").to::<Callable>();
    let toys = box_.get("toys").to::<AnyArray>();
    for mut toy in toys
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .filter(|toy| toy.is_instance_valid())
    {
        let Some(body) = obj(&toy, "body").and_then(|body| body.try_cast::<RigidBody3D>().ok())
        else {
            continue;
        };
        let position = body.get_global_position();
        let from = position - at;
        let dist = f64::from(from.length());
        if dist > radius {
            continue;
        }
        let away = if dist > 0.01 {
            from / dist as f32
        } else {
            Vector3::UP
        };
        let direction = (away + Vector3::UP * 0.35).normalized_or_zero();
        let scale = scales
            .iter()
            .find(|(item, _)| item == &toy)
            .map_or(1., |(_, factor)| *factor);
        let push = speed * (1. - dist / radius) * (mass(&toy) * scale).max(0.25);
        if push <= 0. || (sight.is_valid() && !sight.call(vslice![at, position]).booleanize()) {
            continue;
        }
        props::hit(
            box_,
            &mut toy,
            &body.to_variant(),
            position,
            direction,
            push,
        );
    }
}

fn fling(crates: &mut Obj, at: Vector3, radius: f64, speed: f64) {
    if !CRATES.extends(crates) || CRATES.own(crates) != 0 {
        crates.call("blast", vslice![at, radius, speed]);
        return;
    }
    let toys = crates.get("_toys").to::<VarDictionary>();
    if toys.is_empty() {
        return;
    }
    let Some(mut box_) = obj(crates, "_box") else {
        return;
    };
    if !box_
        .clone()
        .try_cast::<Node3D>()
        .is_ok_and(|node| node.is_inside_tree())
        || !obj(&box_, "rules").is_some_and(|r| flag(&r, "enabled"))
    {
        return;
    }
    let Some(config) = obj(crates, "game").and_then(|game| obj(&game, "config")) else {
        return;
    };
    let low = num(&config, "crate_blast_min");
    let high = num(&config, "crate_blast_max");
    let mut scales = Vec::new();
    for (id, row) in toys.iter_shared() {
        let Ok(toy) = row.try_to::<Obj>() else {
            continue;
        };
        let factor = props::factor(crates, id.to(), "blast_force", low, high);
        scales.push((toy, factor));
    }
    if scales.iter().any(|(_, factor)| *factor > 0.) {
        blast(&mut box_, at, radius, speed, &scales);
    }
}

#[godot_api(secondary)]
impl GSSimZzPropCarry {
    #[func]
    pub(crate) fn blast_props(mut game: Obj, at: Vector3, radius: f64, kind: StringName) {
        let speed = 12. * props::multiplier(&mut game, &kind.to_variant(), &"default".to_variant());
        if !flag(&game, "authoritative") {
            return;
        }
        let radius = radius.max(2.);
        if let Some(mut crates) = obj(&game, "crates") {
            fling(&mut crates, at, radius, speed);
        }
        if let Some(mut toys) = obj(&game, "map").and_then(|map| obj(&map, "toys")) {
            blast(&mut toys, at, radius, speed, &[]);
        }
    }
}
