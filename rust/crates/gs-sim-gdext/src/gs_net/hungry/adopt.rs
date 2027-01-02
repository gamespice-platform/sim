//! Client adoption of a round replacement and the first state before prediction.
use super::{Obj, num, obj, whole, world::GSSimHungryWorldNode};
use crate::stock::Stock;
use godot::builtin::math::ApproxEq;
use godot::prelude::*;
static WORLD: Stock = Stock::new(
    "hungry_world.gd",
    &["set_tick", "adopt_world_size", "adopt_field_seed"],
);
static ADOPT: Stock = Stock::new(
    "hungry_world_adopt.gd",
    &[
        "adopt_layout",
        "adopt_predicted",
        "adopt_projectile",
        "drop_projectile",
    ],
);
static FIELD: Stock = Stock::new("hungry_field.gd", &["reseed", "alive_ids"]);
static SCATTER: Stock = Stock::new("gs_2d_scatter.gd", &["reseed", "clear"]);
static SHOT: Stock = Stock::new("hungry_projectile.gd", &["position_at"]);
fn table(o: &Obj, key: &str) -> VarDictionary {
    o.get(key).to()
}
fn tick(world: &mut Obj, tick: i64) {
    if WORLD.own(world) & 1 != 0 {
        world.call("set_tick", vslice![tick]);
    } else {
        world.set("_tick", &tick.to_variant());
    }
}
fn size(world: &mut Obj, size: Vector2) {
    if WORLD.own(world) & 2 != 0 {
        world.call("adopt_world_size", vslice![size]);
        return;
    }
    if size.x <= 1. || size.y <= 1. || size.approx_eq(&world.get("world_size").to::<Vector2>()) {
        return;
    }
    let Some(mut arena) = obj(world, "arena") else {
        return;
    };
    let rect = Rect2::new(-size * 0.5, size);
    world.set("world_size", &size.to_variant());
    arena.set("bounds", &rect.to_variant());
    if let Some(mut body) = obj(&arena, "body") {
        body.set("bounds", &rect.to_variant());
    }
    if let Some(mut field) = obj(world, "field") {
        field.call("set_bounds", vslice![rect]);
    }
}
fn layout(world: &mut Obj, id: StringName) {
    if ADOPT.own(world) & 1 != 0 {
        world.call("adopt_layout", vslice![id]);
        return;
    }
    let (Some(arena), Some(mut factory)) = (obj(world, "arena"), obj(world, "HungryLayout")) else {
        return;
    };
    let layout = factory.call("for_id", vslice![id, arena.get("bounds")]);
    world.set("layout", &layout);
}
fn rules(world: &mut Obj, remote: &Obj) {
    if ADOPT.own(world) & 2 != 0 {
        world.call("adopt_predicted", vslice![*remote]);
        return;
    }
    if !["rush_multiplier", "frost_multiplier", "max_speed"]
        .iter()
        .all(|key| num(remote, key) > 0.)
        || num(remote, "merge_delay_sec") < 0.
        || num(remote, "merge_delay_sec").is_nan()
        || whole(remote, "split_cooldown_ticks") < 0
        || whole(remote, "eject_cooldown_ticks") < 0
    {
        return;
    }
    let (Some(mut predicted), Some(mut tunables)) =
        (obj(world, "predicted"), obj(world, "tunables"))
    else {
        return;
    };
    for key in [
        "rush_multiplier",
        "frost_multiplier",
        "split_cooldown_ticks",
        "eject_cooldown_ticks",
        "max_speed",
        "merge_delay_sec",
    ] {
        predicted.set(key, &remote.get(key));
    }
    tunables.set("max_speed", &remote.get("max_speed"));
    if let Some(mut mass) = obj(&tunables, "mass_rules") {
        mass.set("merge_delay_sec", &remote.get("merge_delay_sec"));
    }
}
fn reset(scatter: &mut Obj, seed: i64) {
    if SCATTER.own(scatter) != 0 {
        scatter.call("reseed", vslice![seed]);
        return;
    }
    scatter.set("seed_value", &seed.to_variant());
    table(scatter, "_alive").clear();
    scatter.set("_sorted_dirty", &true.to_variant());
    for key in ["_taken", "_placed"] {
        scatter.set(key, &0i64.to_variant());
    }
}
pub(super) fn seed(world: &mut Obj, seed: i64) {
    if WORLD.own(world) & 4 != 0 {
        world.call("adopt_field_seed", vslice![seed]);
        return;
    }
    let (Some(mut field), Some(grid)) = (
        obj(world, "field"),
        obj(world, "arena").and_then(|arena| obj(&arena, "grid")),
    ) else {
        return;
    };
    let hooks = FIELD.own(&field);
    if hooks & 2 != 0 {
        for id in field
            .call("alive_ids", &[])
            .to::<Array<i64>>()
            .iter_shared()
        {
            crate::gs_2d::grid::remove(&grid, id);
        }
    } else {
        for (i, name) in ["food", "fruit", "items", "_planted"].iter().enumerate() {
            let alive = if i == 3 {
                table(&field, name)
            } else {
                let Some(points) = obj(&field, name) else {
                    continue;
                };
                table(&points, "_alive")
            };
            for id in alive.keys_array().iter_shared() {
                crate::gs_2d::grid::remove(&grid, (i as i64 + 1) * 1_000_000 + id.to::<i64>());
            }
        }
    }
    if hooks & 1 != 0 {
        field.call("reseed", vslice![seed]);
    } else {
        field.set("_seed", &seed.to_variant());
        for (name, salt) in [("food", 0), ("fruit", 0x5f1e), ("items", 0x17e3)] {
            if let Some(mut points) = obj(&field, name) {
                reset(&mut points, seed ^ salt);
            }
        }
        for key in ["_planted", "_added", "_removed"] {
            table(&field, key).clear();
        }
    }
    world.emit_signal("field_changed", &[]);
}
pub(super) fn hello(
    world: &mut Obj,
    at: i64,
    bounds: Vector2,
    level: StringName,
    predicted: Obj,
    initial: i64,
) {
    tick(world, at);
    size(world, bounds);
    layout(world, level);
    seed(world, initial);
    rules(world, &predicted);
}
pub(super) fn shot(world: &mut Obj, shot: &Variant) {
    if ADOPT.own(world) & 4 != 0 {
        world.call("adopt_projectile", vslice![*shot]);
        return;
    }
    let Ok(projectile) = shot.try_to::<Obj>() else {
        return;
    };
    let id = whole(&projectile, "id");
    if id <= 0 {
        return;
    }
    table(world, "_shots").set(id, shot);
    let next = whole(world, "_next_shot_id").max(id + 1);
    world.set("_next_shot_id", &next.to_variant());
}
pub(super) fn drop_shot(world: &mut Obj, id: i64) {
    if ADOPT.own(world) & 8 != 0 {
        world.call("drop_projectile", vslice![id]);
    } else {
        table(world, "_shots").remove(id);
    }
}
pub(super) fn position(shot: &Obj, tick: i64, rate: i64) -> Vector2 {
    if SHOT.own(shot) != 0 {
        return shot.clone().call("position_at", vslice![tick, rate]).to();
    }
    let distance = super::creatures::distance(shot, tick, rate);
    shot.get("origin").to::<Vector2>() + shot.get("direction").to::<Vector2>() * distance as f32
}
#[godot_api(secondary)]
impl GSSimHungryWorldNode {
    #[func(gd_self)]
    fn set_tick(this: Gd<Self>, value: i64) {
        let _entered = crate::stock::entered(&this, "set_tick");
        tick(&mut this.upcast(), value)
    }
    #[func(gd_self)]
    fn adopt_world_size(this: Gd<Self>, value: Vector2) {
        let _entered = crate::stock::entered(&this, "adopt_world_size");
        size(&mut this.upcast(), value)
    }
    #[func(gd_self)]
    fn adopt_layout(this: Gd<Self>, layout_id: StringName) {
        let _entered = crate::stock::entered(&this, "adopt_layout");
        layout(&mut this.upcast(), layout_id)
    }
    #[func(gd_self)]
    fn adopt_field_seed(this: Gd<Self>, new_seed: i64) {
        let _entered = crate::stock::entered(&this, "adopt_field_seed");
        seed(&mut this.upcast(), new_seed)
    }
    #[func(gd_self)]
    fn adopt_predicted(this: Gd<Self>, carried: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "adopt_predicted");
        if let Some(carried) = carried {
            rules(&mut this.upcast(), &carried)
        }
    }
    #[func(gd_self)]
    fn adopt_projectile(this: Gd<Self>, projectile: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "adopt_projectile");
        shot(&mut this.upcast(), &projectile.to_variant())
    }
    #[func(gd_self)]
    fn drop_projectile(this: Gd<Self>, shot_id: i64) {
        let _entered = crate::stock::entered(&this, "drop_projectile");
        drop_shot(&mut this.upcast(), shot_id)
    }
}
