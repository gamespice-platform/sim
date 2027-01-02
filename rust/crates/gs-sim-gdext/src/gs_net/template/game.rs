// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::Obj;
use crate::{coin_grab_port::GSSimCoinGrab, stock::Stock};
use godot::builtin::AnyDictionary;
use godot::classes::{Node, RandomNumberGenerator};
use godot::prelude::*;
const RADIUS: f32 = 22.;
const COIN: f32 = 11.;
static WORLD: Stock = Stock::new(
    "tpl_game.gd",
    &["move", "collect", "can_be_harmed", "_free_spot", "tick"],
);
fn players(game: &Obj) -> AnyDictionary {
    game.get("players").to()
}
pub(crate) fn stock(game: &Obj) -> bool {
    WORLD.extends(game)
}
pub(crate) fn allowed(game: &mut Obj, id: &Variant) -> bool {
    if WORLD.own(game) & 4 != 0 {
        game.call("can_be_harmed", std::slice::from_ref(id))
            .booleanize()
    } else {
        game.get("harm_gate")
            .try_to::<Callable>()
            .ok()
            .is_none_or(|gate| !gate.is_valid() || gate.call(std::slice::from_ref(id)).booleanize())
    }
}
pub(crate) fn spot(game: &Obj) -> Vector2 {
    if WORLD.own(game) & 8 != 0 {
        return game.clone().call("_free_spot", &[]).to();
    }
    let Ok(mut rng) = game.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return Vector2::ZERO;
    };
    let size = game.get("size").to::<Vector2>();
    let margin = COIN * 3.;
    let mut point = Vector2::ZERO;
    let players = players(game);
    for _ in 0..16 {
        point = Vector2::new(
            rng.randf_range(margin, size.x - margin),
            rng.randf_range(margin, size.y - margin),
        );
        if players.iter_shared().all(|(_, v)| {
            v.try_to::<Obj>().ok().is_none_or(|who| {
                who.get("position").to::<Vector2>().distance_to(point) >= RADIUS * 3.
            })
        }) {
            break;
        }
    }
    point
}
fn rules(game: &Obj) -> Option<Gd<GSSimCoinGrab>> {
    game.get("_rules").try_to().ok()
}
pub(super) fn advance(game: &mut Obj, player: &mut Obj, delta: f64) {
    if WORLD.own(game) & 1 != 0 {
        game.call("move", &[player.to_variant(), delta.to_variant()]);
    } else if let Some(rules) = rules(game) {
        rules
            .bind()
            .move_player(player.clone(), delta, game.get("size").to());
    }
}
pub(super) fn collect(game: &mut Obj, player: &mut Obj) -> i64 {
    if WORLD.own(game) & 2 != 0 {
        return game.call("collect", &[player.to_variant()]).to();
    }
    rules(game).map_or(-1, |rules| {
        rules.bind().collect(game.clone(), player.clone())
    })
}
pub(super) fn tick(mut game: Obj, delta: f64) {
    if WORLD.own(&game) & 16 != 0 {
        game.call("tick", &[delta.to_variant()]);
        return;
    }
    if WORLD.own(&game) & 3 == 0
        && let Some(rules) = rules(&game)
    {
        rules.bind().tick(game, delta);
        return;
    }
    for value in players(&game).values_array().iter_shared() {
        let Ok(mut player) = value.try_to::<Obj>() else {
            continue;
        };
        advance(&mut game, &mut player, delta);
        collect(&mut game, &mut player);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTplGame {
    base: Base<Node>,
}
#[godot_api]
impl GSSimTplGame {
    #[func(gd_self)]
    fn move_player(this: Gd<Self>, mut who: Obj, delta: f64) {
        advance(&mut this.upcast(), &mut who, delta);
    }
    #[func(gd_self)]
    fn collect(this: Gd<Self>, mut who: Obj) -> i64 {
        let _entered = crate::stock::entered(&this, "collect");
        collect(&mut this.upcast(), &mut who)
    }
    #[func(gd_self)]
    fn _free_spot(this: Gd<Self>) -> Vector2 {
        let _entered = crate::stock::entered(&this, "_free_spot");
        spot(&this.upcast())
    }
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        let _entered = crate::stock::entered(&this, "tick");
        tick(this.upcast(), delta);
    }
    #[func]
    fn drawn(player: Obj, alpha: f64) -> Vector2 {
        crate::coin_grab_port::client::GSSimCoinClient::new_gd()
            .bind()
            .drawn_position(player, alpha, f64::from(RADIUS))
    }
}
