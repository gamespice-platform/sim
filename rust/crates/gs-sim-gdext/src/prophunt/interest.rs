//! `GSSimPropInterest`: who one client's snapshot is about (`PhInterest`), over every entity in one call.
//! Everybody, except that a hunter is told of no prop and no toy while the props hide.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node;
use godot::prelude::*;

type Obj = Gd<Object>;

/// `PhGame.Phase.HIDE`.
const HIDE: i64 = 1;
const PROPS: i64 = 1;
const HUNTERS: i64 = 2;

static GAME: Stock = Stock::new("ph_game.gd", &["team_of"]);
static PLAYER: Stock = Stock::new("ph_player.gd", &[]);
static INTEREST: Stock = Stock::new("ph_interest.gd", &["_evaluate_into"]);
/// gs-props' `GSPropBody`.
static TOY: Stock = Stock::new("gs_prop_toy.gd", &[]);

fn parent(identity: &Obj) -> Option<Obj> {
    let node = identity.clone().try_cast::<Node>().ok()?;
    node.get_parent().map(Gd::upcast)
}

/// `PhGame.team_of`, asked of a game that answers it itself.
fn team(game: &mut Obj, own: bool, sides: &AnyDictionary, player: &Obj) -> i64 {
    let id = player.get("player_id");
    let side = if own {
        game.call("team_of", &[id])
    } else {
        sides.get(&id).unwrap_or_default()
    };
    side.try_to_relaxed().unwrap_or(0)
}

/// `PhInterest._evaluate_into` of `interest` without a script call. `false` for another strategy, or a subclass with its own.
#[cfg_attr(not(feature = "net_core"), allow(dead_code))]
pub(crate) fn tell(interest: &Obj, out: &Variant, observer: &Variant, all: &Variant) -> bool {
    if !INTEREST.extends(interest) || INTEREST.own(interest) != 0 {
        return false;
    }
    let game = interest.get("game").try_to::<Obj>().ok();
    told(out, observer.try_to::<Obj>().ok(), all, game);
    true
}

/// Appends to `out` everything of `all` that `observer`'s client is told about.
fn told(out: &Variant, observer: Option<Obj>, all: &Variant, game: Option<Obj>) {
    let everything = || {
        out.call("append_array", std::slice::from_ref(all));
    };
    let (Some(observer), Some(mut game)) = (observer, game) else {
        return everything();
    };
    if !game.get("phase").try_to::<i64>().is_ok_and(|v| v == HIDE) {
        return everything();
    }
    let Some(watcher) = parent(&observer).filter(|body| PLAYER.extends(body)) else {
        return everything();
    };
    let own = GAME.own(&game) != 0;
    let sides = game.get("sides").to::<AnyDictionary>();
    if team(&mut game, own, &sides, &watcher) != HUNTERS {
        return everything();
    }
    let peer = observer.get("owner_peer_id");
    for value in all.to::<AnyArray>().iter_shared() {
        let Ok(entity) = value.try_to::<Obj>() else {
            continue;
        };
        let told = entity.get("always_relevant").booleanize()
            || entity.get("owner_peer_id") == peer
            || parent(&entity).is_none_or(|body| {
                if PLAYER.extends(&body) {
                    team(&mut game, own, &sides, &body) != PROPS
                } else {
                    !TOY.extends(&body)
                }
            });
        if told {
            out.call("append", std::slice::from_ref(&value));
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropInterest {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPropInterest {
    /// Appends to `out` everything of `all` that `observer`'s client is told about.
    #[func]
    fn fill(&self, out: Variant, observer: Option<Obj>, all: Variant, game: Option<Obj>) {
        crate::calls::hit("GSSimPropInterest.fill");
        told(&out, observer, &all, game);
    }
}
