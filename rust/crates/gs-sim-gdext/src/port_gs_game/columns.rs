//! The Tab board columns of the shipped games, read from their own worlds: GameSpice Server asks for every seat's while
//! anybody holds the board. A module that declares `_game_board_fields` is asked instead.

use crate::game_frame::obj;
use crate::net_glue::int;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

static PROPS: Stock = Stock::new("ph_module.gd", &[]);
static HIDERS: Stock = Stock::new("hs_module.gd", &[]);
static MURDER: Stock = Stock::new("mm_module_vote.gd", &[]);
static ZOMBIE: Stock = Stock::new("zz_module.gd", &[]);
static LOOK: Stock = Stock::new("lm_module.gd", &[]);
static DELIVERY: Stock = Stock::new("dd_module.gd", &[]);

const TEAM_OF: &[&str] = &["team_of"];
static PROPS_GAME: Stock = Stock::new("ph_game.gd", TEAM_OF);
static HIDERS_GAME: Stock = Stock::new("hs_game_state.gd", TEAM_OF);
static MURDER_GAME: Stock = Stock::new("mm_game_state.gd", TEAM_OF);

/// `ZzGame.SURVIVORS`: a player is on no other side of the board.
const SURVIVORS: i64 = 1;
/// `MmGame.BYSTANDERS`: what everybody in the round is shown as.
const BYSTANDERS: i64 = 1;

/// `module`'s own columns for `session`; empty for another game's module, and for a seat with no player.
pub(super) fn of(module: &Obj, session: &Obj) -> VarDictionary {
    let Some(game) = obj(module, "game") else {
        return VarDictionary::new();
    };
    if PROPS.extends(module) {
        sided(&game, session, &PROPS_GAME, |side| side)
    } else if HIDERS.extends(module) {
        sided(&game, session, &HIDERS_GAME, |side| side)
    } else if MURDER.extends(module) {
        // Never the real side: the board would name the murderer.
        sided(&game, session, &MURDER_GAME, |side| {
            if side > 0 { BYSTANDERS } else { 0 }
        })
    } else if ZOMBIE.extends(module) {
        seated(&game, session)
            .map(|who| {
                vdict! {
                    "points" => &who.get("points"),
                    "kills" => &who.get("commons_killed"),
                    "specials" => &who.get("specials_killed"),
                    "team" => SURVIVORS,
                }
            })
            .unwrap_or_default()
    } else if LOOK.extends(module) {
        account(session)
            .and_then(|key| entry(&game, "players", &key))
            .map(|who| {
                vdict! {
                    "level" => &who.get("level"),
                    "best" => &who.get("best"),
                    "won" => &who.get("won"),
                }
            })
            .unwrap_or_default()
    } else if DELIVERY.extends(module) {
        delivery(&game, session).unwrap_or_default()
    } else {
        VarDictionary::new()
    }
}

fn table(of: &Obj, name: &str) -> Option<AnyDictionary> {
    of.get(name).try_to().ok()
}

fn entry(game: &Obj, name: &str, key: &StringName) -> Option<Obj> {
    table(game, name)?.get(&key.to_variant())?.try_to().ok()
}

/// The player of `session`, kept under `u<userid>`.
fn seated(game: &Obj, session: &Obj) -> Option<Obj> {
    let key = StringName::from(&format!("u{}", int(&session.get("userid"))));
    entry(game, "players", &key)
}

/// `uid:<account>`, or `None` for a seat with no account.
fn account(session: &Obj) -> Option<StringName> {
    if !session.has_method("uid") {
        return None;
    }
    let uid = session.clone().call("uid", &[]).stringify().to_string();
    (!uid.is_empty()).then(|| StringName::from(&format!("uid:{uid}")))
}

fn sided(game: &Obj, session: &Obj, stock: &Stock, shown: fn(i64) -> i64) -> VarDictionary {
    let Some(who) = seated(game, session) else {
        return VarDictionary::new();
    };
    let id = who.get("player_id");
    let side = if stock.own(game) & 1 != 0 {
        int(&game.clone().call("team_of", &[id]))
    } else {
        table(game, "sides")
            .and_then(|sides| sides.get(&id))
            .map_or(0, |side| int(&side))
    };
    vdict! { "points" => &who.get("points"), "team" => shown(side) }
}

/// The driver's bank account, which only the server has.
fn delivery(game: &Obj, session: &Obj) -> Option<VarDictionary> {
    let key = account(session)?;
    if !table(game, "drivers")?.contains_key(&key.to_variant()) {
        return None;
    }
    let mut bank = obj(game, "bank")?;
    let account: AnyDictionary = table(&bank, "accounts")
        .and_then(|all| all.get(&key.to_variant()))
        // The first time an account is asked for, the bank loads it from its store.
        .unwrap_or_else(|| bank.call("account", &[key.to_variant()]))
        .try_to()
        .ok()?;
    let id = account
        .get(&"truck".to_variant())
        .map(|id| id.stringify())
        .unwrap_or_default();
    let name = obj(game, "trucks")
        .and_then(|trucks| table(&trucks, "trucks"))
        .and_then(|all| all.get(&StringName::from(&id).to_variant()))
        .and_then(|truck| truck.try_to::<AnyDictionary>().ok())
        .and_then(|truck| truck.get(&"name".to_variant()))
        .map_or_else(|| id.clone(), |name| name.stringify());
    let whole = |name: &str| account.get(&name.to_variant()).map_or(0, |v| int(&v));
    Some(vdict! {
        "money" => whole("money"),
        "deliveries" => whole("deliveries"),
        "truck" => &name,
    })
}
