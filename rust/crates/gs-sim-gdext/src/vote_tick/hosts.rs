//! What the shipped games and hosts hand a vote: who may vote, whether a round is being played, whether a ballot is
//! due. While a ballot is open, or a change waits for a round, the director asks these every tick, so each is a static
//! a host binds to an instance id through `GSSimStatic`, which makes a callable that passes `is_valid()`. A host with a
//! rule of its own sets any other callable.

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::classes::{Node, WeakRef};
use godot::prelude::*;

use super::{GSSimVoteTick, Obj, flag, int, obj};
use crate::stock::Stock;

/// `GSMatch.State.LIVE`.
const LIVE: i64 = 3;

fn by_id(id: i64) -> Option<Obj> {
    Obj::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

/// A vote's name for the client with this session number.
fn seat(number: i64, prefix: &str) -> Variant {
    StringName::from(format!("{prefix}{number}").as_str()).to_variant()
}

/// The players of `world`, a dictionary keyed by `u<session number>`, who are not bots.
pub(crate) fn humans(world: &Obj) -> VarArray {
    let mut out = VarArray::new();
    let Ok(players) = world.get("players").try_to::<AnyDictionary>() else {
        return out;
    };
    for (id, player) in players.iter_shared() {
        let Ok(Some(player)) = player.try_to::<Option<Obj>>() else {
            continue;
        };
        if flag(&player, "is_bot") {
            continue;
        }
        let id = id.stringify().to_string();
        let number = id.strip_prefix('u').unwrap_or(&id).parse::<i64>();
        if let Some(number) = number.ok().filter(|number| *number > 0) {
            out.push(&seat(number, ""));
        }
    }
    out
}

/// Whether `game`'s `match_node` has a round live. No match is "cannot tell", which holds a change as a live one does.
fn live(game: Option<Obj>) -> bool {
    game.and_then(|game| obj(&game, "match_node"))
        .is_none_or(|node| playing(&node))
}

fn playing(node: &Obj) -> bool {
    static MATCH: Stock = Stock::new("gs_match.gd", &["is_live"]);
    if MATCH.own(node) != 0 {
        return node.clone().call("is_live", &[]).booleanize();
    }
    int(node, "state") == LIVE
}

/// How many vote on Airdrift's map: everybody but the record ghost and the bots. None for any other game.
pub(super) fn racers(game: &Obj) -> Option<i64> {
    static RACE: Stock = Stock::new("airdrift_vote.gd", &["_voters"]);
    /// `AirdriftGame.GHOST_ID`.
    const GHOST: &str = "u900000001";
    if !RACE.extends(game) || RACE.own(game) != 0 {
        return None;
    }
    let players = obj(game, "_crew")
        .and_then(|_| obj(game, "game"))
        .and_then(|world| world.get("players").try_to::<AnyDictionary>().ok());
    let Some(players) = players else {
        return Some(0);
    };
    let held = players.iter_shared().filter(|(id, player)| {
        id.stringify() != GString::from(GHOST)
            && !player
                .try_to::<Option<Obj>>()
                .ok()
                .flatten()
                .is_some_and(|player| flag(&player, "is_bot"))
    });
    Some(held.count() as i64)
}

/// The `GSMatch` beside the director whose rounds `host` counts, looked for once and then held weakly.
fn hosted_match(host: &mut Obj) -> Option<Obj> {
    let held = obj(host, "_match_ref")
        .and_then(|held| held.try_cast::<WeakRef>().ok())
        .and_then(|held| held.get_ref().try_to::<Gd<Node>>().ok());
    if let Some(found) = held
        && found.is_instance_valid()
        && found.is_inside_tree()
    {
        return Some(found.upcast());
    }
    host.set("_match_ref", &Variant::nil());
    // A game change frees the old game's director before the next periodic scan finds the new one.
    let from = host.get("_rounds_from");
    if !from.is_nil() && obj(host, "_rounds_from").is_none() {
        host.call("_rescan", &[]);
    }
    let mut node = obj(host, "_rounds_from")?.try_cast::<Node>().ok()?;
    let server = obj(host, "server").map(|server| server.instance_id());
    loop {
        let found = node
            .find_children_ex("*")
            .type_("GSMatch")
            .recursive(true)
            .owned(false)
            .done();
        if let Some(found) = found.iter_shared().next() {
            host.set("_match_ref", &godot::global::weakref(&found.to_variant()));
            return Some(found.upcast());
        }
        if server == Some(node.instance_id()) {
            return None;
        }
        // The tree's root has no parent, which ends the walk.
        node = node.get_parent()?;
    }
}

#[godot_api(secondary)]
impl GSSimVoteTick {
    /// Who may vote in the world with this instance id: the session number of everybody in `players` who is not a bot.
    #[func]
    fn humans_of(world: i64) -> VarArray {
        crate::calls::hit("GSSimVoteTick.humans_of");
        by_id(world).map_or_else(VarArray::new, |world| humans(&world))
    }

    /// The session number, after [param prefix], of every client playing on the `server` of this host.
    #[func]
    fn seated_at(host: i64, prefix: GString) -> VarArray {
        crate::calls::hit("GSSimVoteTick.seated_at");
        let mut out = VarArray::new();
        if let Some(server) = by_id(host).and_then(|host| obj(&host, "server")) {
            let prefix = prefix.to_string();
            for session in crate::session_list::playing(&server) {
                out.push(&seat(int(&session, "userid"), &prefix));
            }
        }
        out
    }

    /// The session number of every key in the `game.players` of this module that its `bridge` knows a peer for.
    #[func]
    fn keyed_at(module: i64) -> VarArray {
        crate::calls::hit("GSSimVoteTick.keyed_at");
        let mut out = VarArray::new();
        let Some(module) = by_id(module) else {
            return out;
        };
        let table = |of: &str, key: &str| {
            obj(&module, of).and_then(|of| of.get(key).try_to::<AnyDictionary>().ok())
        };
        let (Some(players), Some(peers), Some(sessions)) = (
            table("game", "players"),
            table("bridge", "_peer_of_key"),
            table("server", "_sessions"),
        ) else {
            return out;
        };
        for key in players.keys_array().iter_shared() {
            let peer = peers.get(&key).and_then(|v| v.try_to::<i64>().ok());
            let session = peer
                .filter(|peer| *peer > 0)
                .and_then(|peer| sessions.get(peer))
                .and_then(|v| v.try_to::<Option<Obj>>().ok().flatten());
            if let Some(session) = session {
                out.push(&seat(int(&session, "userid"), ""));
            }
        }
        out
    }

    /// The id of every player of the Fatal Contact `game` of this host, lowest first.
    #[func]
    fn shooters_at(host: i64) -> VarArray {
        crate::calls::hit("GSSimVoteTick.shooters_at");
        let mut out = VarArray::new();
        let Some(mut game) = by_id(host).and_then(|host| obj(&host, "game")) else {
            return out;
        };
        #[cfg(feature = "motor")]
        let ids = crate::fc_tick::who::ids(&mut game);
        #[cfg(not(feature = "motor"))]
        let ids = game.call("player_ids", &[]);
        for id in ids
            .try_to::<AnyArray>()
            .iter()
            .flat_map(|ids| ids.iter_shared())
        {
            out.push(&seat(id.try_to::<i64>().unwrap_or_default(), ""));
        }
        out
    }

    /// Whether the world with this instance id has a round live, or has no match to ask.
    #[func]
    fn round_live(world: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.round_live");
        live(by_id(world))
    }

    /// [method round_live] of this host's `game`.
    #[func]
    fn round_live_at(host: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.round_live_at");
        live(by_id(host).and_then(|host| obj(&host, "game")))
    }

    /// The match whose rounds this game host waits for, or null. See `TmcVote._rounds_match`.
    #[func]
    fn match_of(host: i64) -> Option<Obj> {
        crate::calls::hit("GSSimVoteTick.match_of");
        hosted_match(&mut by_id(host)?)
    }

    /// Whether the match of [method match_of] has a round live, or there is none to ask.
    #[func]
    fn hosted_live(host: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.hosted_live");
        by_id(host)
            .and_then(|mut host| hosted_match(&mut host))
            .is_none_or(|node| int(&node, "state") == LIVE)
    }

    /// How many are in the `players` of the game with this instance id: a director's `player_count_fn`.
    #[func]
    fn players_of(game: i64) -> i64 {
        crate::calls::hit("GSSimVoteTick.players_of");
        by_id(game)
            .and_then(|game| game.get("players").try_to::<AnyDictionary>().ok())
            .map_or(0, |players| players.len() as i64)
    }

    /// How many clients of the server with this instance id are past joining: a director's `player_count_fn`.
    #[func]
    fn playing_of(server: i64) -> i64 {
        crate::calls::hit("GSSimVoteTick.playing_of");
        by_id(server).map_or(0, |server| {
            crate::session_list::playing(&server).len() as i64
        })
    }

    /// Whether a person is mid-haul in this Dangerous Delivery module. A module's own `_anyone_hauling` is asked.
    #[func]
    fn hauling(module: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.hauling");
        by_id(module).is_some_and(|mut module| crate::delivery::module::hauling(&mut module))
    }

    /// The stock answer of [method hauling], for the module's own `_anyone_hauling`.
    #[func]
    fn hauled(module: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.hauled");
        by_id(module).is_some_and(|module| crate::delivery::module::hauled(&module))
    }

    /// Whether the world with this instance id plays its last round on the map.
    #[func]
    fn last_round(world: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.last_round");
        by_id(world).is_some_and(|world| {
            obj(&world, "config").is_some_and(|config| {
                int(&config, "rounds_per_map") - int(&world, "_rounds_on_map") <= 1
            })
        })
    }

    /// Whether the map of the world with this instance id names no next one.
    #[func]
    fn last_map(world: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.last_map");
        by_id(world).is_some_and(|world| {
            let doc = world.get("map_doc").try_to::<AnyDictionary>().ok();
            doc.and_then(|doc| doc.get("next"))
                .is_none_or(|next| next.stringify().is_empty())
        })
    }
}
