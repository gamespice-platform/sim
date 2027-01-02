//! `GSTeamSpectate`'s answers for the spectator manager: the participants, their side numbers, who lives, where the eyes
//! are and who may watch whom. Asked per viewer, target and tick.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::Node;
use godot::prelude::*;

use super::{Obj, is_playing, read_callable};
use crate::names::{held, names, read, read_array, read_dict};
use crate::stock::Stock;

names!(Keys {
    teams,
    rules,
    alive_fn,
    pose_fn,
    round_live_fn,
    round_live,
    playing_ids = "_playing_ids",
    revision,
    team_of = "_team_of",
    order = "_order",
    ask_team_of = "team_of",
    ask_keys = "keys",
    ask_members = "members",
    watch_non_playing,
    open_after_round,
    spectator_team,
    spectators_see_everybody,
    unassigned_may_watch,
    dead_see_enemies,
    fall_back_when_team_gone,
    game,
    players,
    fc_players = "_players",
    health,
    alive,
    is_alive,
    controller,
    state,
    motor,
    pitch,
    eye_transform,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static ROSTER: Stock = Stock::new("gs_team_roster.gd", &["team_of", "keys", "members"]);
const TEAM_OF: u32 = 1;
const KEYS_OF: u32 = 2;
const MEMBERS: u32 = 4;

const STACK_HOOKS: &[&str] = &["_alive_of_key", "_pose_of_key"];
static FC: Stock = Stock::new("fc_player_stack.gd", STACK_HOOKS);
static AIR: Stock = Stock::new("airdrift_player_stack.gd", STACK_HOOKS);
static PLAYLOT: Stock = Stock::new("playlot_player_stack.gd", STACK_HOOKS);
static FC_GAME: Stock = Stock::new("fc_game.gd", &["player_for"]);
static FC_PLAYER: Stock = Stock::new("fc_player.gd", &["is_alive"]);
static CONTROLLER: Stock = Stock::new("gs_fps_controller.gd", &["eye_transform"]);

/// The game whose player stack a hook belongs to, with what tells its players apart.
#[derive(Clone, Copy, PartialEq)]
enum Stack {
    /// `game.players`, by the key as a StringName.
    Named,
    /// `FcGame._players`, by the id the key prints.
    Fc,
}

/// The stack behind `hook` while it is the game's own `STACK_HOOKS[which]`; `None`: call the hook.
fn stack(hook: &Callable, which: usize) -> Option<(Stack, Obj)> {
    if hook.method_name()? != STACK_HOOKS[which] || hook.get_bound_arguments_count() != 0 {
        return None;
    }
    let host = hook.object()?;
    let kind = [
        (Stack::Fc, &FC),
        (Stack::Named, &AIR),
        (Stack::Named, &PLAYLOT),
    ]
    .into_iter()
    .find(|(_, stock)| stock.extends(&host) && stock.own(&host) & 1 << which == 0)?
    .0;
    let game = KEYS.with(|k| held::<Object>(&host, &k.game))?;
    if kind == Stack::Fc && FC_GAME.own(&game) != 0 {
        return None;
    }
    Some((kind, game))
}

fn entry(kind: Stack, game: &Obj, key: &GString, k: &Keys) -> Option<Variant> {
    match kind {
        Stack::Named => read_dict(game, &k.players).get(&StringName::from(key)),
        Stack::Fc => read_dict(game, &k.fc_players).get(key.to_int()),
    }
}

fn living(owner: &Obj, key: &GString, k: &Keys) -> bool {
    let alive_fn = read_callable(owner, &k.alive_fn);
    if !alive_fn.is_valid() {
        return false;
    }
    let Some((kind, game)) = stack(&alive_fn, 0) else {
        return alive_fn.call(&[key.to_variant()]).booleanize();
    };
    let Some(player) = entry(kind, &game, key, k) else {
        return false;
    };
    if kind == Stack::Named {
        return true;
    }
    let Ok(mut player) = player.try_to::<Obj>() else {
        return false;
    };
    if FC_PLAYER.own(&player) != 0 {
        return player.call(&k.is_alive, &[]).booleanize();
    }
    held::<Object>(&player, &k.health).is_some_and(|h| read::<bool>(&h, &k.alive))
}

/// `GSFpsController.eye_transform`; the controller is asked only when it has a rule of its own or no motor yet.
fn eyes(controller: &Obj, k: &Keys) -> Transform3D {
    if CONTROLLER.own(controller) == 0
        && let Some(state) = held::<Object>(controller, &k.state)
        && let Some(motor) = held::<Object>(controller, &k.motor)
        && let Some(at) = crate::script_answers::eye(&motor, &state)
    {
        let yaw = crate::fps_state::read::<f64>(&state, "yaw").to_radians() as f32;
        let pitch = read::<f64>(&state, &k.pitch).to_radians() as f32;
        let basis = Basis::from_axis_angle(Vector3::UP, yaw)
            * Basis::from_axis_angle(Vector3::RIGHT, pitch);
        return Transform3D::new(basis, at);
    }
    controller
        .clone()
        .call(&k.eye_transform, &[])
        .try_to()
        .unwrap_or(Transform3D::IDENTITY)
}

fn side_of(roster: &Obj, key: &GString, k: &Keys) -> StringName {
    if ROSTER.own(roster) & TEAM_OF != 0 {
        return roster
            .clone()
            .call(&k.ask_team_of, &[key.to_variant()])
            .try_to_relaxed()
            .unwrap_or_default();
    }
    read_dict(roster, &k.team_of)
        .get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn plays(roster: &Obj, side: &StringName, k: &Keys) -> bool {
    held::<Object>(roster, &k.teams).is_some_and(|set| is_playing(&set, side))
}

fn own_side_empty(owner: &Obj, roster: &Obj, side: &StringName, k: &Keys) -> bool {
    if ROSTER.own(roster) & MEMBERS != 0 {
        let members = roster
            .clone()
            .call(&k.ask_members, &[side.to_variant()])
            .try_to::<PackedStringArray>()
            .unwrap_or_default();
        return !members.as_slice().iter().any(|key| living(owner, key, k));
    }
    let order = read::<PackedStringArray>(roster, &k.order);
    !order
        .as_slice()
        .iter()
        .any(|key| side_of(roster, key, k) == *side && living(owner, key, k))
}

/// The base of `GSTeamSpectate`.
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTeamSpectate {
    /// The last participants, and what they were made from: the roster, its revision and the rule.
    watched: PackedStringArray,
    watched_of: Option<InstanceId>,
    watched_at: i64,
    watched_all: bool,
    base: Base<Node>,
}

#[godot_api]
impl GSSimTeamSpectate {
    /// GameSpice Spectate's integer for a named side: one-based over the playing sides, zero for any other.
    #[func(gd_self)]
    fn team_index(this: Gd<Self>, team_id: Variant) -> i64 {
        crate::calls::hit("GSSimTeamSpectate.team_index");
        let side = StringName::from(&team_id.stringify());
        KEYS.with(|k| {
            read_array(&this, &k.playing_ids)
                .iter_shared()
                .position(|id| id.try_to_relaxed::<StringName>().is_ok_and(|id| id == side))
                .map_or(0, |at| at as i64 + 1)
        })
    }

    /// The next [method _participants] walks the roster again.
    #[func]
    fn _forget_watched(&mut self) {
        crate::calls::hit("GSSimTeamSpectate._forget_watched");
        self.watched_of = None;
    }

    /// Everybody who can be watched, sorted; kept until somebody joins, leaves or changes sides.
    #[func(gd_self)]
    fn _participants(mut this: Gd<Self>) -> PackedStringArray {
        crate::calls::hit("GSSimTeamSpectate._participants");
        KEYS.with(|k| {
            let Some(roster) = held::<Object>(&this, &k.teams) else {
                return PackedStringArray::new();
            };
            let all = held::<Object>(&this, &k.rules)
                .is_some_and(|rules| read::<bool>(&rules, &k.watch_non_playing));
            let revision = read::<i64>(&roster, &k.revision);
            {
                let me = this.bind();
                if me.watched_of == Some(roster.instance_id())
                    && me.watched_at == revision
                    && me.watched_all == all
                {
                    return me.watched.clone();
                }
            }
            let keys = if ROSTER.own(&roster) & KEYS_OF != 0 {
                let keys = roster.clone().call(&k.ask_keys, &[]);
                keys.try_to::<PackedStringArray>().unwrap_or_default()
            } else {
                read::<PackedStringArray>(&roster, &k.order)
            };
            let mut out = PackedStringArray::new();
            for key in keys.as_slice() {
                if all || plays(&roster, &side_of(&roster, key, k), k) {
                    out.push(key);
                }
            }
            out.sort();
            let mut me = this.bind_mut();
            me.watched = out.clone();
            me.watched_of = Some(roster.instance_id());
            me.watched_at = revision;
            me.watched_all = all;
            out
        })
    }

    #[func(gd_self)]
    fn _team_index(this: Gd<Self>, key: Variant) -> i64 {
        crate::calls::hit("GSSimTeamSpectate._team_index");
        let side = KEYS.with(|k| {
            held::<Object>(&this, &k.teams).map(|roster| side_of(&roster, &key.stringify(), k))
        });
        side.map_or(0, |side| Self::team_index(this, side.to_variant()))
    }

    #[func(gd_self)]
    fn _alive(this: Gd<Self>, key: Variant) -> bool {
        crate::calls::hit("GSSimTeamSpectate._alive");
        let owner = this.upcast::<Object>();
        KEYS.with(|k| living(&owner, &key.stringify(), k))
    }

    #[func(gd_self)]
    fn _pose(this: Gd<Self>, key: Variant) -> Transform3D {
        crate::calls::hit("GSSimTeamSpectate._pose");
        let owner = this.upcast::<Object>();
        let key = key.stringify();
        KEYS.with(|k| {
            let pose_fn = read_callable(&owner, &k.pose_fn);
            if !pose_fn.is_valid() {
                return Transform3D::IDENTITY;
            }
            let Some((kind, game)) = stack(&pose_fn, 1) else {
                let pose = pose_fn.call(&[key.to_variant()]);
                return pose.try_to().unwrap_or(Transform3D::IDENTITY);
            };
            entry(kind, &game, &key, k)
                .and_then(|player| player.try_to::<Obj>().ok())
                .and_then(|player| held::<Object>(&player, &k.controller))
                .map_or(Transform3D::IDENTITY, |controller| eyes(&controller, k))
        })
    }

    /// The side policy, GameSpice Spectate's extra filter: it runs after that addon's own force-camera rule, so
    /// nothing here relaxes what the operator set.
    #[func(gd_self)]
    fn _may_watch(this: Gd<Self>, viewer: Variant, target: Variant) -> bool {
        crate::calls::hit("GSSimTeamSpectate._may_watch");
        let owner = this.upcast::<Object>();
        let (viewer, target) = (viewer.stringify(), target.stringify());
        KEYS.with(|k| {
            let Some(roster) = held::<Object>(&owner, &k.teams) else {
                return true;
            };
            let Some(rules) = held::<Object>(&owner, &k.rules) else {
                return false;
            };
            let rule = |name: &StringName| read::<bool>(&rules, name);
            let mine = side_of(&roster, &viewer, k);
            let theirs = side_of(&roster, &target, k);
            if !rule(&k.watch_non_playing) && !plays(&roster, &theirs, k) {
                return false;
            }
            if mine == theirs {
                return true;
            }
            // From here on, the viewer is looking at a side that is not their own.
            if rule(&k.open_after_round) {
                let live = read_callable(&owner, &k.round_live_fn);
                if !read::<bool>(&owner, &k.round_live)
                    || live.is_valid() && !live.call(&[]).booleanize()
                {
                    return true;
                }
            }
            if mine == read::<StringName>(&rules, &k.spectator_team) {
                return rule(&k.spectators_see_everybody);
            }
            if mine.is_empty() || !plays(&roster, &mine, k) {
                return rule(&k.unassigned_may_watch);
            }
            // A living player watching is a replay or a demo, which GameSpice Spectate's own rule already allowed.
            // With nobody left on the viewer's side, a camera with nothing to point at reads as a frozen game.
            living(&owner, &viewer, k)
                || rule(&k.dead_see_enemies)
                || (rule(&k.fall_back_when_team_gone) && own_side_empty(&owner, &roster, &mine, k))
        })
    }
}
