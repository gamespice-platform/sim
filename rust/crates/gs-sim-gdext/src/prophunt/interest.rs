//! `GSSimPropInterest`: who one client's snapshot is about (`PhInterest`), over every entity in one call.
//! Everybody, except that a hunter is told of no prop and no toy while the props hide.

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
        let everything = || {
            out.call("append_array", std::slice::from_ref(&all));
        };
        let (Some(observer), Some(mut game)) = (observer, game) else {
            return everything();
        };
        if game.get("phase").try_to::<i64>() != Ok(HIDE) {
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
}
