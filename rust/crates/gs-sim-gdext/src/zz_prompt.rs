//! The two loops of game-zombie-zone's use prompt, which `ZzClient._prompt` words: the survivor in reach of a hand,
//! and the thing on the floor nearest the middle of the view.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::stock::Stock;

/// A game's own `is_down` and `feet` are asked instead.
static PLAYERS: Stock = Stock::new("zz_player.gd", &["is_down", "feet"]);
const OWN_DOWN: u32 = 1;
const OWN_FEET: u32 = 2;

/// How far off the aim a thing may lie and still be the one meant.
const OFF_AIM: f64 = 0.7;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzPrompt {}

fn feet(of: &mut Gd<Object>) -> Vector3 {
    if PLAYERS.own(of) & OWN_FEET != 0 {
        return of.call("feet", &[]).try_to().unwrap_or_default();
    }
    let state = of
        .get("controller")
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
        .and_then(|c| c.get("state").try_to::<Option<Gd<Object>>>().ok().flatten());
    match state {
        Some(state) => crate::fps_state::get(&state, "position")
            .try_to()
            .unwrap_or_default(),
        None => of
            .clone()
            .try_cast::<Node3D>()
            .map_or(Vector3::ZERO, |n| n.get_global_position()),
    }
}

#[godot_api]
impl GSSimZzPrompt {
    /// `[1, survivor]` for one of `survivors` down within `revive_range` of `player`, else `[2, survivor]` for a dead
    /// one within `defib_range` (negative: no defibrillator), else empty.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hand(
        &self,
        survivors: AnyArray,
        player: Gd<Object>,
        revive_range: f64,
        defib_range: f64,
        life_down: i64,
        life_dead: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzPrompt.hand");
        let from = feet(&mut player.clone());
        let others = || {
            survivors
                .iter_shared()
                .filter_map(|s| s.try_to::<Gd<Object>>().ok())
                .filter(|o| o.is_instance_valid() && *o != player)
        };
        let near = |o: &mut Gd<Object>, range: f64| f64::from(feet(o).distance_to(from)) <= range;
        for mut other in others() {
            let down = if PLAYERS.own(&other) & OWN_DOWN != 0 {
                other.call("is_down", &[]).booleanize()
            } else {
                other
                    .get("life")
                    .try_to::<i64>()
                    .is_ok_and(|l| l == life_down)
            };
            if down && near(&mut other, revive_range) {
                return varray![1_i64, &other];
            }
        }
        if defib_range >= 0.0 {
            for mut other in others() {
                if other
                    .get("life")
                    .try_to::<i64>()
                    .is_ok_and(|l| l == life_dead)
                    && near(&mut other, defib_range)
                {
                    return varray![2_i64, &other];
                }
            }
        }
        VarArray::new()
    }

    /// The key of `loot` (id to node) within `reach` that lies nearest the aim, or null.
    #[func]
    pub(crate) fn loot(
        &self,
        loot: AnyDictionary,
        eye: Vector3,
        aim: Vector3,
        reach: f64,
    ) -> Variant {
        crate::calls::hit("GSSimZzPrompt.loot");
        let mut best = Variant::nil();
        let mut best_off = OFF_AIM;
        for (id, value) in loot.iter_shared() {
            let Ok(node) = value.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if !node.is_instance_valid() {
                continue;
            }
            let to = node.get_global_position() + Vector3::new(0.0, 0.25, 0.0) - eye;
            let along = to.dot(aim);
            if along < 0.0 || f64::from(along) > reach {
                continue;
            }
            let off = f64::from((to - aim * along).length());
            if off < best_off && labelled(&node.upcast()) {
                best_off = off;
                best = id;
            }
        }
        best
    }
}

/// Whether a thing has something to say: one with an empty `label` has not.
fn labelled(node: &Gd<Node>) -> bool {
    !node.has_meta("label") || !node.get_meta("label").stringify().is_empty()
}
