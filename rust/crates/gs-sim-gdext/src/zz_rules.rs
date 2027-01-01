//! game-zombie-zone's per-tick game rules: the round's phase, the win and loss check, the objectives, the module's game
//! tick and the scoreboard pings. Each works on the script object it is given and calls its events by name, so a script
//! that overrides one is still asked.

use crate::stock::Stock;
pub(crate) mod objective;
mod roster;
use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

const SURVIVORS: i64 = 1;
const IDLE: i64 = 0;
const READY: i64 = 1;
const PLAY: i64 = 2;
const DOWN_SECONDS: f64 = 2.0;

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
}
fn num(of: &Obj, name: &str) -> f64 {
    real(&of.get(name))
}
fn int(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}
fn vector3(v: &Variant) -> Vector3 {
    if let Ok(at) = v.try_to::<Vector3>() {
        return at;
    }
    match v.try_to::<VarArray>() {
        Ok(a) if a.len() >= 3 => Vector3::new(
            real(&a.at(0)) as f32,
            real(&a.at(1)) as f32,
            real(&a.at(2)) as f32,
        ),
        _ => Vector3::ZERO,
    }
}

fn advance_objectives(world: &mut Obj) {
    let index = crate::zz_asks::current_objective(world);
    if index < 0 {
        return;
    }
    let Ok(doc) = world.get("map_doc").try_to::<VarDictionary>() else {
        return;
    };
    let Some(o) = doc
        .get("objectives")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .and_then(|a| a.get(index as usize))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let at = index.to_variant();
    let state = world
        .get("objective_states")
        .call("get", std::slice::from_ref(&at))
        .to_string();
    match state.as_str() {
        "waiting" => {
            let kind = o.get("kind").map(|v| v.to_string()).unwrap_or_default();
            if kind != "reach" {
                return;
            }
            #[cfg(all(feature = "brain", feature = "interp"))]
            if let Some(roster) = team(world)
                && let (Ok(players), Ok(sides)) =
                    (world.get("players").try_to(), world.get("sides").try_to())
                && roster.bind().anybody_near(
                    players,
                    sides,
                    SURVIVORS,
                    vector3(&o.get("at").unwrap_or_default()),
                    real(&o.get("radius").unwrap_or_default()),
                )
            {
                objective::used(world, index);
            }
        }
        "holding" => {
            let until = world
                .get("objective_progress")
                .call("get", std::slice::from_ref(&at));
            if crate::zz_asks::now(world) >= real(&until) {
                objective::finish(world, index);
            }
        }
        _ => {}
    }
}

fn decide(world: &mut Obj, won: bool, why: &str) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    ))]
    crate::zz::map_events::decide(world, won, &GString::from(why));
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    )))]
    world.call("_decide", vslice![won, why]);
}

fn check_round(world: &mut Obj) {
    if flag(world, "_decided") {
        return;
    }
    #[cfg(all(feature = "brain", feature = "interp"))]
    let Some(roster) = team(world) else { return };
    let (Ok(players), Ok(sides)) = (
        world
            .get("players")
            .try_to::<godot::builtin::AnyDictionary>(),
        world.get("sides").try_to::<godot::builtin::AnyDictionary>(),
    ) else {
        return;
    };
    if players.is_empty() {
        return;
    }
    #[cfg(all(feature = "brain", feature = "interp"))]
    let count = roster
        .bind()
        .standing(players.clone(), sides.clone(), SURVIVORS);
    #[cfg(not(all(feature = "brain", feature = "interp")))]
    let count = Vector2i::ZERO;
    if count.y == 0 {
        let now = crate::zz_asks::now(world);
        let since = num(world, "_lost_since");
        if since < 0.0 {
            world.set("_lost_since", &now.to_variant());
        } else if now - since >= DOWN_SECONDS {
            let why = if count.x > 0 {
                "everybody is down"
            } else {
                "everybody is dead"
            };
            decide(world, false, why);
        }
        return;
    }
    world.set("_lost_since", &(-1.0f64).to_variant());
    if int(&world.get("phase")) != PLAY || crate::zz_asks::is_survival(world) {
        return;
    }
    #[cfg(all(feature = "brain", feature = "interp"))]
    let inside = world
        .get("map_doc")
        .try_to()
        .is_ok_and(|doc| roster.bind().all_in(players, sides, SURVIVORS, doc));
    #[cfg(not(all(feature = "brain", feature = "interp")))]
    let inside = false;
    if !inside {
        world.set("end_hold", &0.0f64.to_variant());
        return;
    }
    let held = num(world, "end_hold") + crate::zz_asks::tick_seconds(world);
    world.set("end_hold", &held.to_variant());
    let needed = obj(world, "config").map_or(0.0, |c| num(&c, "end_hold_seconds"));
    if held >= needed {
        decide(world, true, "made it to the shelter");
    }
}

fn advance_play(world: &mut Obj, delta: &Variant, grace: &mut Option<Obj>) {
    let mut graced = || grace.as_mut().is_some_and(|g| active(g));
    if crate::zz_asks::is_survival(world) && flag(world, "authoritative") && !graced() {
        let states = world.get("objective_states").to::<Array<StringName>>();
        let ready = states.is_empty() || states.at(0) == "done";
        if ready {
            if obj(world, "survival").is_none() {
                world.call("_start_survival", &[]);
            }
            if let Some(mut survival) = obj(world, "survival") {
                if SURVIVAL.extends(&survival) && SURVIVAL.own(&survival) == 0 {
                    crate::zz_rules_waves::GSSimZzWaves::survival_tick(
                        survival.clone(),
                        real(delta),
                    );
                } else {
                    survival.call("tick", std::slice::from_ref(delta));
                }
                let elapsed = match obj(&survival, "waves") {
                    Some(waves) => num(&waves, "elapsed"),
                    None => num(world, "survival_elapsed") + real(delta),
                };
                world.set("survival_elapsed", &elapsed.to_variant());
            }
        }
    }
    if let Some(mut infection) = obj(world, "infection")
        && flag(world, "authoritative")
        && !graced()
    {
        if INFECTION.extends(&infection) && INFECTION.own(&infection) == 0 {
            crate::zz_rules_waves::GSSimZzWaves::infection_tick(infection, real(delta));
        } else {
            infection.call("tick", std::slice::from_ref(delta));
        }
    }
    if let Some(mut possession) = obj(world, "possession")
        && flag(world, "authoritative")
    {
        #[cfg(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "zombie",
            feature = "weapon",
            feature = "timer"
        ))]
        if POSSESSION.extends(&possession) && POSSESSION.own(&possession) == 0 {
            crate::zz_small_ticks::GSSimZzSmallTicks::possession(possession, 1 << 5, 1 << 6);
        } else {
            possession.call("tick", std::slice::from_ref(delta));
        }
        #[cfg(not(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "zombie",
            feature = "weapon",
            feature = "timer"
        )))]
        possession.call("tick", std::slice::from_ref(delta));
    }
    if GAME.own(world) & 1 != 0 {
        world.call("_advance_objectives", std::slice::from_ref(delta));
    } else {
        advance_objectives(world);
    }
    check(world);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzRules {}

#[godot_api]
impl GSSimZzRules {
    /// `ZzGame._advance_phase`.
    #[func]
    pub(crate) fn advance_phase(mut world: Obj, delta: f64) {
        crate::calls::hit("GSSimZzRules.advance_phase");
        let phase = int(&world.get("phase"));
        if phase == IDLE {
            return;
        }
        let elapsed = num(&world, "phase_elapsed") + delta;
        world.set("phase_elapsed", &elapsed.to_variant());
        if phase == READY
            && let Some(horde) = obj(&world, "horde")
            && flag(&horde, "_map_nav_pending")
        {
            world.set("phase_elapsed", &0.0f64.to_variant());
            return;
        }
        let delta = delta.to_variant();
        let mut grace = obj(&world, "grace");
        if phase == PLAY
            && let Some(g) = grace.as_mut()
            && active(g)
        {
            grace_tick(g, real(&delta));
        }
        match int(&world.get("phase")) {
            READY => {
                let start = obj(&world, "config").map_or(0.0, |c| num(&c, "start_grace_seconds"));
                if left_start(&mut world) || num(&world, "phase_elapsed") >= start {
                    world.call("_begin_play", &[]);
                } else {
                    check(&mut world);
                }
            }
            PLAY => advance_play(&mut world, &delta, &mut grace),
            _ => {}
        }
    }

    /// `ZzGame._check_round`.
    #[func]
    fn check_round(mut world: Obj) {
        crate::calls::hit("GSSimZzRules.check_round");
        check_round(&mut world);
    }

    /// `ZzGame._advance_objectives`.
    #[func]
    fn advance_objectives(mut world: Obj) {
        crate::calls::hit("GSSimZzRules.advance_objectives");
        advance_objectives(&mut world);
    }

    /// `ZzModule._game_tick`.
    #[func]
    pub(crate) fn game_tick(mut module: Obj, delta: f64, roster_interval: f64) {
        crate::calls::hit("GSSimZzRules.game_tick");
        crate::zz_npc_threads::follow(&mut module);
        if let Some(mut vote) = obj(&module, "vote") {
            static VOTE: Stock = Stock::new("zz_vote.gd", &["advance"]);
            if VOTE.extends(&vote) && VOTE.own(&vote) == 0 {
                Self::vote_advance(vote, delta)
            } else {
                vote.call("advance", vslice![delta]);
            }
        }
        if let Some(mut bans) = obj(&module, "voteban") {
            static BANS: Stock = Stock::new("gs_vote_bans.gd", &["advance"]);
            if BANS.extends(&bans) && BANS.own(&bans) == 0 {
                if let Ok(tick) = bans
                    .get("_tick")
                    .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
                {
                    tick.bind().ban(bans, delta);
                }
            } else {
                bans.call("advance", vslice![delta]);
            }
        }
        let since = num(&module, "_since_roster_check") + delta;
        let due = since >= roster_interval;
        module.set(
            "_since_roster_check",
            &(if due { 0.0 } else { since }).to_variant(),
        );
        if due {
            roster::fill(&mut module);
            static MODULE: Stock = Stock::new("zz_module.gd", &["_note_pings"]);
            if MODULE.own(&module) == 0 {
                Self::note_pings(module.clone())
            } else {
                module.call("_note_pings", &[]);
            }
        }
    }

    /// `ZzModule._note_pings`.
    #[func]
    pub(crate) fn note_pings(module: Obj) {
        crate::calls::hit("GSSimZzRules.note_pings");
        let (Some(world), Some(server)) = (obj(&module, "game"), obj(&module, "server")) else {
            return;
        };
        let Ok(players) = world.get("players").try_to::<VarDictionary>() else {
            return;
        };
        for session in crate::session_list::playing(&server) {
            let id = format!("u{}", int(&session.get("userid")));
            let who = players
                .get(&StringName::from(id.as_str()).to_variant())
                .and_then(|v| v.try_to::<Option<Obj>>().ok().flatten());
            if let Some(mut who) = who {
                who.set("ping_ms", &session.get("ping_ms"));
            }
        }
    }
    /// `ZzVote.advance`: the map vote's clock, and when the map's one vote opens.
    #[func]
    fn vote_advance(mut vote: Obj, delta: f64) {
        crate::calls::hit("GSSimZzRules.vote_advance");
        let Some(mut director) = obj(&vote, "director") else {
            return;
        };
        use crate::vote_tick::GSSimVoteTick;
        static DIRECTOR: Stock = Stock::new("gs_vote_director.gd", &["advance"]);
        static FEED: Stock = Stock::new("gs_vote_ballot_feed.gd", &["poll"]);
        if DIRECTOR.extends(&director) && DIRECTOR.own(&director) == 0 {
            if let Ok(tick) = director.get("_native_tick").try_to::<Gd<GSSimVoteTick>>() {
                GSSimVoteTick::advance(tick, director.clone(), delta);
            }
        } else {
            director.call("advance", vslice![delta]);
        }
        if let Some(mut feed) = obj(&vote, "feed") {
            if FEED.extends(&feed) && FEED.own(&feed) == 0 {
                if let Ok(watch) = feed.get("_watch").try_to::<Gd<GSSimVoteTick>>() {
                    GSSimVoteTick::poll(watch, feed);
                }
            } else {
                feed.call("poll", &[]);
            }
        }
        if flag(&director, "hibernating") {
            return;
        }
        let asked = |name: &str| {
            let gate = vote.get(name).try_to::<Callable>().ok()?;
            gate.is_valid().then(|| gate.call(&[]).booleanize())
        };
        if asked("round_in_progress_fn") == Some(false) {
            return;
        }
        let on_map = num(&vote, "_on_map_sec") + delta;
        let early = on_map < num(&vote, "open_after_sec");
        let opened = flag(&vote, "_opened_this_map");
        let not_due = !opened && !early && asked("due_fn") == Some(false);
        vote.set("_on_map_sec", &on_map.to_variant());
        if opened || early || not_due {
            return;
        }
        let few = |list: Variant| list.try_to::<AnyArray>().map_or(true, |a| a.len() < 2);
        if voters(&mut vote).len() < 2 {
            return;
        }
        vote.set("_opened_this_map", &true.to_variant());
        let Some(mut source) = obj(&vote, "source") else {
            return;
        };
        if !few(source.call("choices", &[])) {
            vote.call("_open_vote", &[]);
        }
    }

    /// `GSVoteDirector.voters_fn` of the ZzVote with this instance id, asked every tick a ballot is open. By id, so the
    /// director holds no reference to its owner.
    #[func]
    fn voters_of(vote: i64) -> AnyArray {
        crate::calls::hit("GSSimZzRules.voters_of");
        by_id(vote).map_or_else(crate::any_dict::no_array, |mut vote| voters(&mut vote))
    }

    /// `GSVoteDirector.player_count_fn` of the same vote.
    #[func]
    fn voter_count_of(vote: i64) -> i64 {
        crate::calls::hit("GSSimZzRules.voter_count_of");
        by_id(vote).map_or(0, |mut vote| voters(&mut vote).len() as i64)
    }

    /// `ZzVote.voters_fn` of the ZzGame with this instance id: the session number of everybody who is not a bot.
    #[func]
    fn humans_of(world: i64) -> VarArray {
        crate::calls::hit("GSSimZzRules.humans_of");
        let mut out = VarArray::new();
        let Some(players) =
            by_id(world).and_then(|w| w.get("players").try_to::<AnyDictionary>().ok())
        else {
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
            let seat = id.strip_prefix('u').unwrap_or(&id).parse::<i64>();
            if let Some(seat) = seat.ok().filter(|seat| *seat > 0) {
                out.push(&StringName::from(seat.to_string().as_str()).to_variant());
            }
        }
        out
    }
}

fn by_id(id: i64) -> Option<Obj> {
    Obj::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

/// Who may vote on the next map: `voters_fn`'s list, nobody without one. A mod's `_voters` is still asked.
fn voters(vote: &mut Obj) -> AnyArray {
    static VOTE: Stock = Stock::new("zz_vote.gd", &["_voters"]);
    let list = if VOTE.own(vote) != 0 {
        vote.call("_voters", &[])
    } else {
        match vote.get("voters_fn").try_to::<Callable>() {
            Ok(asks) if asks.is_valid() => asks.call(&[]),
            _ => return crate::any_dict::no_array(),
        }
    };
    list.try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &["_advance_objectives", "_check_round", "_anybody_left_start"],
);
static GRACE: Stock = Stock::new("gs_npc_director_grace.gd", &["is_active", "tick"]);
static SURVIVAL: Stock = Stock::new("zz_survival.gd", &["tick"]);
static INFECTION: Stock = Stock::new("zz_infection.gd", &["tick"]);
static POSSESSION: Stock = Stock::new("zz_possession.gd", &["tick"]);

#[cfg(all(feature = "brain", feature = "interp"))]
fn team(world: &Obj) -> Option<Gd<crate::zz_team::GSSimZzTeam>> {
    world.get("roster").try_to().ok()
}

fn check(world: &mut Obj) {
    if GAME.own(world) & 2 != 0 {
        world.call("_check_round", &[]);
    } else {
        check_round(world);
    }
}

fn left_start(world: &mut Obj) -> bool {
    if GAME.own(world) & 4 != 0 {
        return world.call("_anybody_left_start", &[]).booleanize();
    }
    #[cfg(all(feature = "brain", feature = "interp"))]
    if let (Some(roster), Ok(players), Ok(sides), Ok(doc)) = (
        team(world),
        world.get("players").try_to(),
        world.get("sides").try_to(),
        world.get("map_doc").try_to(),
    ) {
        let left = roster.bind().left_start(players, sides, SURVIVORS, doc);
        return left == 1 || left < 0 && num(world, "phase_elapsed") >= 3.0;
    }
    false
}

fn active(grace: &mut Obj) -> bool {
    if !GRACE.extends(grace) || GRACE.own(grace) & 1 != 0 {
        return grace.call("is_active", &[]).booleanize();
    }
    flag(grace, "_active")
}

fn grace_tick(grace: &mut Obj, delta: f64) {
    if !GRACE.extends(grace) || GRACE.own(grace) & 2 != 0 {
        grace.call("tick", &[delta.to_variant()]);
        return;
    }
    let left = (num(grace, "left") - delta).max(0.0);
    grace.set("left", &left.to_variant());
    if left <= 0.0 {
        grace.set("_active", &false.to_variant());
        grace.emit_signal("ended", &[false.to_variant()]);
    }
}

pub(crate) fn module_tick(module: &mut Obj, delta: f64) -> bool {
    static MODULE: Stock = Stock::new("zz_module.gd", &["_game_tick"]);
    if !MODULE.extends(module) || MODULE.own(module) != 0 {
        return false;
    }
    let interval = 2.0;
    GSSimZzRules::game_tick(module.clone(), delta, interval);
    true
}
