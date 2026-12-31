//! What a mode, the console and the HUD ask a world by name; the native tick goes straight to the same functions.
use super::world::{GSSimHungryWorldNode, grid, rules};
use super::{AnyArray, AnyDictionary, Obj, body, flag, monster, num, obj, whole};
use crate::hunger_level::GSSimHungerLevel;
use godot::prelude::*;

/// The most of `wanted` mass `piece` can have where it stands: its mass now if the rocks already hold it.
pub(super) fn mass_that_fits(world: &Obj, piece: &Obj, wanted: f64) -> f64 {
    let (Some(by), Some(arena), Some(layout), Some(state)) = (
        rules(world),
        obj(world, "arena"),
        obj(world, "layout"),
        obj(piece, "state"),
    ) else {
        return wanted;
    };
    let blocks = layout.get("blocks").to::<PackedVector3Array>();
    if blocks.is_empty() {
        return wanted;
    }
    GSSimHungerLevel::new_gd().bind_mut().mass_that_fits(
        state.get("position").to(),
        num(&state, "mass"),
        wanted,
        num(&by, "base_radius"),
        num(&by, "radius_exponent"),
        arena.get("bounds").to(),
        blocks,
    )
}

#[godot_api(secondary)]
impl GSSimHungryWorldNode {
    /// `cap`: the most of `wanted` the piece can have and still fit where it stands.
    #[func(gd_self)]
    fn _mass_that_fits(this: Gd<Self>, piece: Obj, wanted: f64) -> f64 {
        mass_that_fits(&this.upcast(), &piece, wanted)
    }
    /// Moves one monster's pieces and pushes them apart: what a mode's own `_roam` calls as `super`.
    #[func(gd_self)]
    fn _roam(this: Gd<Self>, monster: Variant, _command: Variant, _delta: f64) {
        let world: Obj = this.upcast();
        let Some((wrapper, mut native)) = body(&world) else {
            return;
        };
        let mut one = VarArray::new();
        one.push(&monster);
        let top = obj(&world, "tunables").map_or(0., |by| num(&by, "max_speed"));
        native.bind_mut().roam_all(
            one.upcast_any_array(),
            wrapper.get("_speeds").to::<AnyDictionary>(),
            top,
            whole(&world, "_tick"),
            flag(&world, "is_authority"),
        );
    }
    /// Everything a player should be told about: pieces and food in their view, `limit` ids at most.
    #[func(gd_self)]
    fn interest_for(
        this: Gd<Self>,
        player_id: i64,
        #[opt(default = 420)] limit: i64,
    ) -> Array<i64> {
        let world: Obj = this.upcast();
        let Some(monster) = monster(&world, player_id).filter(|m| flag(m, "alive")) else {
            return Array::new();
        };
        let (Some((_, mut native)), Some(grid), Some(arena)) =
            (body(&world), grid(&world), obj(&world, "arena"))
        else {
            return Array::new();
        };
        let extent = arena.get("interest_extent").to();
        native
            .bind_mut()
            .interest_ids(grid, monster, extent, 95., 1_000_000, limit)
    }
    /// The `count` heaviest monsters, the heaviest first.
    #[func(gd_self)]
    fn leaderboard(this: Gd<Self>, #[opt(default = 10)] count: i64) -> AnyArray {
        let mut world: Obj = this.upcast();
        let all = world.call("monsters", &[]).to::<AnyArray>();
        match body(&world) {
            Some((_, mut native)) => native.bind_mut().heaviest(all, count),
            None => all,
        }
    }
}
