//! Field slots are keyed by their grid id. Only planted food carries a position.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::world::GSSimHungryWorldNode;
use super::{AnyArray, AnyDictionary, Obj, flag, obj, whole};
use crate::grid2d::GSSimGrid2D;
use crate::gs_2d::scatter;
use crate::hunger_level::GSSimHungerLevel;
use crate::stock::Stock;
use godot::classes::RefCounted;
use godot::prelude::*;
use gs_sim_hunger::scatter::tier;
const SPAN: i64 = 1_000_000;
const MASS: [f64; 4] = [1., 3., 9., 24.];
const RADIUS: [f64; 4] = [5., 8., 12., 17.];
const CUTS: [f64; 4] = [0.58, 0.84, 0.96, 1.];
static FIELD: Stock = Stock::new(
    "hungry_field.gd",
    &[
        "take",
        "apply_delta",
        "position_of",
        "radius_of",
        "mass_of",
        "refill",
    ],
);
static WORLD: Stock = Stock::new("hungry_world.gd", &["apply_field_delta", "_cull_blocked"]);
static GRID: Stock = Stock::new("hungry_grid.gd", &["place", "remove"]);
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungryField {
    base: Base<RefCounted>,
}

fn slots(field: &Obj, id: i64) -> Option<Obj> {
    obj(
        field,
        match id / SPAN {
            1 => "food",
            2 => "fruit",
            3 => "items",
            _ => return None,
        },
    )
}
fn planted(field: &Obj, id: i64) -> VarDictionary {
    field
        .get("_planted")
        .to::<VarDictionary>()
        .get(id % SPAN)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v))
}
pub(super) fn variety(field: &Obj, id: i64) -> f64 {
    let Some(mut slot) = slots(field, id) else {
        return 0.;
    };
    if scatter::stock(&slot, 8) {
        scatter::scatter(&slot).variant(id % SPAN)
    } else {
        slot.call("variant_of", &[(id % SPAN).to_variant()])
            .to::<f64>()
    }
}
fn grade(field: &Obj, id: i64) -> usize {
    if id >= 4 * SPAN {
        planted(field, id)
            .get("tier")
            .map_or(1, |v| v.to::<i64>().clamp(0, 3) as usize)
    } else if id / SPAN == 1 {
        tier(variety(field, id), &CUTS)
    } else {
        0
    }
}
pub(super) fn position(field: &Obj, id: i64) -> Vector2 {
    if id >= 4 * SPAN {
        return planted(field, id)
            .get("position")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
    }
    let Some(mut slot) = slots(field, id) else {
        return Vector2::ZERO;
    };
    if !scatter::stock(&slot, 4) {
        return slot
            .call("position_of", &[(id % SPAN).to_variant()])
            .to::<Vector2>();
    }
    crate::hunger::vector(scatter::scatter(&slot).position(id % SPAN))
}
fn radius(field: &Obj, id: i64) -> f64 {
    match id / SPAN {
        1 | 4.. => RADIUS[grade(field, id)],
        2 => 22.,
        3 => 19.,
        _ => 0.,
    }
}
pub(crate) fn food_mass(field: &mut Obj, id: i64) -> f64 {
    if FIELD.own(field) & 16 != 0 {
        return field.call("mass_of", vslice![id]).to();
    }
    mass(field, id)
}
pub(super) fn mass(field: &Obj, id: i64) -> f64 {
    match id / SPAN {
        1 | 4.. => MASS[grade(field, id)],
        2 => 90.,
        _ => 0.,
    }
}
fn change(field: &mut Obj, id: i64, add: bool, row: Option<Variant>) -> bool {
    let index = id % SPAN;
    if id >= 4 * SPAN {
        let mut rows = field.get("_planted").to::<VarDictionary>();
        if !add {
            return rows.remove(index).is_some();
        }
        let Some(row) = row.filter(|v| v.get_type() == VariantType::DICTIONARY) else {
            return false;
        };
        rows.set(index, &row);
        let next = whole(field, "_next_planted").max(index + 1);
        field.set("_next_planted", &next.to_variant());
        return true;
    }
    let Some(mut slot) = slots(field, id) else {
        return false;
    };
    if !scatter::stock(&slot, if add { 2 } else { 1 }) {
        return slot
            .call(if add { "adopt" } else { "take" }, &[index.to_variant()])
            .booleanize();
    }
    if add {
        scatter::adopt(&mut slot, index)
    } else {
        scatter::take(&mut slot, index)
    }
}
pub(super) fn consume(field: &mut Obj, id: i64) -> bool {
    if FIELD.own(field) & 1 != 0 {
        return field.call("take", vslice![id]).booleanize();
    }
    take(field, id)
}
pub(super) fn take(field: &mut Obj, id: i64) -> bool {
    if !change(field, id, false, None) {
        return false;
    }
    if field
        .get("_added")
        .to::<VarDictionary>()
        .remove(id)
        .is_none()
    {
        field.get("_removed").to::<VarDictionary>().set(id, true);
    }
    true
}
fn delta(field: &mut Obj, added: &AnyArray, removed: &AnyArray, planted: &AnyDictionary) {
    for item in removed.iter_shared() {
        change(field, item.to::<i64>(), false, None);
    }
    for item in added.iter_shared() {
        let id = item.to::<i64>();
        change(field, id, true, planted.get(id));
    }
}
pub(super) fn place(grid: &mut Obj, field: &mut Obj, id: i64) {
    let hooks = FIELD.own(field);
    let at = if hooks & 4 != 0 {
        field
            .call("position_of", &[id.to_variant()])
            .to::<Vector2>()
    } else {
        position(field, id)
    };
    let size = if hooks & 8 != 0 {
        field.call("radius_of", &[id.to_variant()]).to::<f64>()
    } else {
        radius(field, id)
    };
    if GRID.extends(grid)
        && GRID.own(grid) & 1 == 0
        && let Ok(mut native) = grid.get("_sim").try_to::<Gd<GSSimGrid2D>>()
    {
        native.bind_mut().place_sized(id, at, size);
        if !grid.get("_native").is_nil() {
            let value = if hooks & 16 != 0 {
                field.call("mass_of", &[id.to_variant()]).to::<f64>()
            } else {
                mass(field, id)
            };
            native.bind_mut().set_worth(id, value);
        }
    } else {
        grid.call(
            "place",
            &[id.to_variant(), at.to_variant(), size.to_variant()],
        );
    }
}
pub(super) fn apply(world: &mut Obj, added: AnyArray, removed: AnyArray, planted: AnyDictionary) {
    if WORLD.own(world) & 1 != 0 {
        world.call(
            "apply_field_delta",
            &[
                added.to_variant(),
                removed.to_variant(),
                planted.to_variant(),
            ],
        );
        return;
    }
    apply_stock(world, added, removed, planted);
}
fn apply_stock(world: &mut Obj, added: AnyArray, removed: AnyArray, planted: AnyDictionary) {
    let (Some(mut field), Some(mut grid)) = (
        obj(world, "field"),
        obj(world, "arena").and_then(|arena| obj(&arena, "grid")),
    ) else {
        return;
    };
    for item in removed.iter_shared() {
        if GRID.own(&grid) & 2 == 0
            && let Ok(mut native) = grid.get("_sim").try_to::<Gd<GSSimGrid2D>>()
        {
            native.bind_mut().remove(item.to::<i64>());
        } else {
            grid.call("remove", &[item]);
        }
    }
    if FIELD.own(&field) & 2 != 0 {
        field.call(
            "apply_delta",
            &[
                added.to_variant(),
                removed.to_variant(),
                planted.to_variant(),
            ],
        );
    } else {
        delta(&mut field, &added, &removed, &planted);
    }
    for item in added.iter_shared() {
        place(&mut grid, &mut field, item.to::<i64>());
    }
    for key in ["_added", "_removed"] {
        field.get(key).to::<VarDictionary>().clear();
    }
    world.emit_signal("field_changed", &[]);
}
pub(super) fn refill(world: &mut Obj) {
    let (Some(mut field), Some(mut grid)) = (
        obj(world, "field"),
        obj(world, "arena").and_then(|arena| obj(&arena, "grid")),
    ) else {
        return;
    };
    let ids = if FIELD.own(&field) & 32 != 0 {
        field.call("refill", &[]).to::<Array<i64>>()
    } else {
        scattered(&field)
    };
    let ids = if WORLD.own(world) & 2 != 0 {
        world
            .call("_cull_blocked", &[ids.to_variant()])
            .to::<Array<i64>>()
    } else {
        cull(world, ids)
    };
    for id in ids.iter_shared() {
        place(&mut grid, &mut field, id);
    }
    if !ids.is_empty() {
        world.emit_signal("field_changed", &[]);
    }
}

/// Fills the three scatters up to their budgets; the grid ids placed.
fn scattered(field: &Obj) -> Array<i64> {
    GSSimHungerLevel::new_gd()
        .bind()
        .refill(field.clone())
        .as_slice()
        .iter()
        .copied()
        .collect()
}

/// Takes back every slot of `ids` that landed inside the level's own geometry; the ids that stay.
fn cull(world: &Obj, ids: Array<i64>) -> Array<i64> {
    let Some(mut field) = obj(world, "field") else {
        return ids;
    };
    let blocks = obj(world, "layout").map_or_else(PackedVector3Array::new, |layout| {
        layout.get("blocks").to::<PackedVector3Array>()
    });
    if ids.is_empty() || blocks.is_empty() || !flag(world, "is_authority") {
        return ids;
    }
    let blocked = GSSimHungerLevel::new_gd().bind_mut().slots_blocked(
        field.clone(),
        ids.clone().upcast_any_array(),
        PackedFloat64Array::from([22., 19., 5., 8., 12., 17.]),
        PackedFloat64Array::from(CUTS),
        blocks,
    );
    let mut kept = Array::new();
    for (at, id) in ids.iter_shared().enumerate() {
        if blocked.as_slice().get(at) == Some(&1) {
            if FIELD.own(&field) & 1 == 0 {
                take(&mut field, id);
            } else {
                field.call("take", &[id.to_variant()]);
            }
        } else {
            kept.push(id);
        }
    }
    kept
}

pub(super) fn plant(
    field: &mut Obj,
    centre: Vector2,
    count: i64,
    tier: i64,
    bounds: Rect2,
) -> Array<i64> {
    static PLANT: Stock = Stock::new("hungry_field.gd", &["plant"]);
    if PLANT.own(field) != 0 {
        return field
            .call("plant", vslice![centre, count, tier, bounds])
            .to();
    }
    let mut ids = Array::new();
    let Some(&radius) = RADIUS.get(tier as usize) else {
        return ids;
    };
    let cap = Vector2::splat(radius as f32);
    let low = bounds.position + cap;
    let high = bounds.position + bounds.size - cap;
    let mut planted = field.get("_planted").to::<VarDictionary>();
    let mut added = field.get("_added").to::<VarDictionary>();
    let mut removed = field.get("_removed").to::<VarDictionary>();
    let mut index = whole(field, "_next_planted");
    for step in 0..count {
        let angle = std::f64::consts::TAU * step as f64 / count as f64;
        let ring = if step % 2 == 0 { 190. * 0.55 } else { 190. };
        let pos = centre + Vector2::new(angle.cos() as f32, angle.sin() as f32) * ring;
        let at = Vector2::new(pos.x.max(low.x).min(high.x), pos.y.max(low.y).min(high.y));
        planted.set(index, &vdict! {"position"=>at,"tier"=>tier});
        let id = index + 4 * SPAN;
        ids.push(id);
        if removed.remove(id).is_none() {
            added.set(id, true);
        }
        index += 1;
    }
    field.set("_next_planted", &index.to_variant());
    ids
}
#[godot_api]
impl GSSimHungryField {
    #[func(gd_self)]
    fn plant(this: Gd<Self>, centre: Vector2, count: i64, tier: i64, bounds: Rect2) -> Array<i64> {
        let _entered = crate::stock::entered(&this, "plant");
        plant(&mut this.upcast(), centre, count, tier, bounds)
    }
    #[func(gd_self)]
    fn position_of(this: Gd<Self>, grid_id: i64) -> Vector2 {
        let _entered = crate::stock::entered(&this, "position_of");
        position(&this.upcast(), grid_id)
    }
    #[func(gd_self)]
    fn radius_of(this: Gd<Self>, grid_id: i64) -> f64 {
        radius(&this.upcast(), grid_id)
    }
    #[func(gd_self)]
    fn mass_of(this: Gd<Self>, grid_id: i64) -> f64 {
        mass(&this.upcast(), grid_id)
    }
    #[func(gd_self)]
    fn tier_of(this: Gd<Self>, grid_id: i64) -> i64 {
        grade(&this.upcast(), grid_id) as i64
    }
    #[func(gd_self)]
    fn fruit_kind_of(this: Gd<Self>, grid_id: i64) -> i64 {
        (variety(&this.upcast(), grid_id) * 3.) as i64 % 3
    }
    #[func(gd_self)]
    fn item_id_of(this: Gd<Self>, grid_id: i64) -> StringName {
        StringName::from(
            ["pepper", "frost", "lure"][(variety(&this.upcast(), grid_id) * 3.) as usize % 3],
        )
    }
    #[func(gd_self)]
    fn _planted_tier(this: Gd<Self>, index: i64) -> i64 {
        grade(&this.upcast(), index + 4 * SPAN) as i64
    }
    #[func(gd_self)]
    fn take(this: Gd<Self>, grid_id: i64) -> bool {
        take(&mut this.upcast(), grid_id)
    }
    /// Places up to each scatter's budget; the grid ids placed.
    #[func(gd_self)]
    fn refill(this: Gd<Self>) -> Array<i64> {
        let _entered = crate::stock::entered(&this, "refill");
        scattered(&this.upcast())
    }
    #[func(gd_self)]
    fn apply_delta(
        this: Gd<Self>,
        added: AnyArray,
        removed: AnyArray,
        #[opt(default=crate::any_dict::Opt(crate::any_dict::no_dict()))]
        planted: crate::any_dict::Opt<AnyDictionary>,
    ) {
        delta(&mut this.upcast(), &added, &removed, &planted.0);
    }
}
#[godot_api(secondary)]
impl GSSimHungryWorldNode {
    #[func(gd_self)]
    fn apply_field_delta(
        this: Gd<Self>,
        added: AnyArray,
        removed: AnyArray,
        #[opt(default=crate::any_dict::Opt(crate::any_dict::no_dict()))]
        planted: crate::any_dict::Opt<AnyDictionary>,
    ) {
        apply_stock(&mut this.upcast(), added, removed, planted.0);
    }
    #[func(gd_self)]
    fn _refill_field(this: Gd<Self>) {
        refill(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _cull_blocked(this: Gd<Self>, ids: Array<i64>) -> Array<i64> {
        cull(&this.upcast(), ids)
    }
}
