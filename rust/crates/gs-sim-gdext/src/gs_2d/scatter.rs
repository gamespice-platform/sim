//! Deterministic 2D slots share the same hash, placement and variant as the
//! native field renderer and collision pass.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::RefCounted;
use godot::prelude::*;
use gs_sim_hunger::scatter::Scatter;
type Obj = Gd<Object>;
static SCATTER: Stock = Stock::new(
    "gs_2d_scatter.gd",
    &["take", "adopt", "position_of", "variant_of"],
);

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSim2DScatter {
    base: Base<RefCounted>,
}

pub(crate) fn scatter(owner: &Obj) -> Scatter {
    let area = owner.get("bounds").to::<Rect2>();
    Scatter::new(
        owner.get("seed_value").to::<i64>(),
        gs_sim_hunger::V2 {
            x: area.position.x,
            y: area.position.y,
        },
        gs_sim_hunger::V2 {
            x: area.size.x,
            y: area.size.y,
        },
        owner.get("margin").to::<f64>(),
    )
}
pub(crate) fn take(owner: &mut Obj, index: i64) -> bool {
    let mut alive = owner.get("_alive").to::<VarDictionary>();
    if alive.remove(index).is_none() {
        return false;
    }
    let taken = owner.get("_taken").to::<i64>() + 1;
    owner.set("_sorted_dirty", &true.to_variant());
    owner.set("_taken", &taken.to_variant());
    true
}
pub(crate) fn adopt(owner: &mut Obj, index: i64) -> bool {
    let mut alive = owner.get("_alive").to::<VarDictionary>();
    if index < 0 || alive.contains_key(index) {
        return false;
    }
    alive.set(index, true);
    let placed = owner.get("_placed").to::<i64>() + 1;
    let next = owner.get("_next_index").to::<i64>().max(index + 1);
    owner.set("_sorted_dirty", &true.to_variant());
    owner.set("_placed", &placed.to_variant());
    owner.set("_next_index", &next.to_variant());
    true
}
pub(crate) fn stock(owner: &Obj, mask: u32) -> bool {
    SCATTER.extends(owner) && SCATTER.own(owner) & mask == 0
}
#[godot_api]
impl GSSim2DScatter {
    #[func(gd_self)]
    fn position_of(this: Gd<Self>, index: i64) -> Vector2 {
        let p = scatter(&this.upcast()).position(index);
        Vector2::new(p.x, p.y)
    }
    #[func(gd_self)]
    fn variant_of(this: Gd<Self>, index: i64) -> f64 {
        scatter(&this.upcast()).variant(index)
    }
    #[func(gd_self)]
    fn alive_count(this: Gd<Self>) -> i64 {
        this.upcast::<Object>()
            .get("_alive")
            .to::<VarDictionary>()
            .len() as i64
    }
    #[func(gd_self)]
    fn is_alive(this: Gd<Self>, index: i64) -> bool {
        this.upcast::<Object>()
            .get("_alive")
            .to::<VarDictionary>()
            .contains_key(index)
    }
    #[func(gd_self)]
    fn take(this: Gd<Self>, index: i64) -> bool {
        take(&mut this.upcast(), index)
    }
    #[func(gd_self)]
    fn adopt(this: Gd<Self>, index: i64) -> bool {
        adopt(&mut this.upcast(), index)
    }
}
