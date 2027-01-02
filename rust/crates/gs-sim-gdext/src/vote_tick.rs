//! `GSSimVoteTick`: a vote's whole tick (gs-vote): its director's timers, its clock with the warning marks, whether a
//! client's clock went stale and whether the open ballot changed. The numbers stay the script's own fields, read and
//! written back here; a script method runs only when something is due.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::global::snappedf;
use godot::prelude::*;

use crate::any_dict;
use crate::stock::Stock;

mod count;
pub(crate) mod hosts;

type Obj = Gd<Object>;

/// One tick of a ballot's feed: what changed since the last send goes out. A feed of a game's own class is asked in script.
pub(crate) fn send_ballot(mut feed: Obj) {
    static FEED: Stock = Stock::new("gs_vote_ballot_feed.gd", &["poll"]);
    if !FEED.extends(&feed) || FEED.own(&feed) != 0 {
        feed.call("poll", &[]);
    } else if let Ok(watch) = feed.get("_watch").try_to::<Gd<GSSimVoteTick>>() {
        GSSimVoteTick::poll(watch, feed);
    }
}

/// A stock director or game wrapper, with the native state kept by that director.
pub(crate) fn drive(mut vote: Obj, delta: f64) {
    static DIRECTOR: Stock = Stock::new("gs_vote_director.gd", &["advance"]);
    static TIMED: Stock = Stock::new("gs_vote_timed_game.gd", &["advance"]);
    static WRAPPED: Stock = Stock::new("gs_vote_round_game.gd", &["advance"]);
    if DIRECTOR.extends(&vote) && DIRECTOR.own(&vote) == 0 {
        if let Ok(native) = vote.get("_native_tick").try_to::<Gd<GSSimVoteTick>>() {
            GSSimVoteTick::advance(native, vote, delta);
        }
        return;
    }
    let timed = TIMED.extends(&vote) && TIMED.own(&vote) == 0;
    if timed || WRAPPED.extends(&vote) && WRAPPED.own(&vote) == 0 {
        if let Some(director) = obj(&vote, "director")
            && let Ok(native) = director.get("_native_tick").try_to::<Gd<GSSimVoteTick>>()
        {
            if timed {
                GSSimVoteTick::timed_game(native, vote, delta);
            } else {
                GSSimVoteTick::round_game(native, vote, delta);
            }
        }
        return;
    }
    vote.call("advance", &[delta.to_variant()]);
}
pub(crate) fn module(module: &Obj, delta: f64) -> bool {
    static HOUSE: Stock = Stock::new("lm_module.gd", &["_game_tick"]);
    static TEMPLATE: Stock = Stock::new("tpl_module.gd", &["_game_tick"]);
    let key = if HOUSE.extends(module) && HOUSE.own(module) == 0 {
        "vote"
    } else if TEMPLATE.extends(module) && TEMPLATE.own(module) == 0 {
        "director"
    } else {
        return false;
    };
    if let Some(vote) = obj(module, key) {
        drive(vote, delta);
    }
    true
}

/// The hooks of a round game's vote that run every tick, called only when the game's class overrides them.
static ROUND: Stock = Stock::new("gs_vote_round_game.gd", &["_ticked", "_ballot_may_open"]);
const TICKED: u32 = 1;
const MAY_OPEN: u32 = 2;
/// Buses From Hell's vote: the ballot's timer waits for the first round, and its answer is read here.
static BOWLS: Stock = Stock::new("bfh_vote.gd", &["_ticked", "_ballot_may_open"]);
static DIRECTOR: Stock = Stock::new("gs_vote_director.gd", &["current_id"]);
/// Smash Copter's vote, whose layout list is watched: `sv_map_rotation` changes which layouts rotate without telling the
/// ballot, and a nomination in between would name a stale list.
static LAYOUTS: Stock = Stock::new("sc_vote.gd", &["_ticked"]);
const LAYOUTS_SEC: f64 = 1.0;
/// `GSVoteRules.Trigger.MANUAL`.
const MANUAL: i64 = 3;

/// `GSVoteDirector.State`.
const RUNNING: i64 = 0;
const VOTING: i64 = 1;
const PENDING: i64 = 2;
const COUNTDOWN: i64 = 4;
/// `GSVoteClockView`'s two limits, in seconds.
const STALE_TOLERANCE: f64 = 1.5;
const RESYNC: f64 = 30.0;

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    let held = of.get(name).try_to::<Option<Obj>>().ok().flatten();
    held.filter(|o| o.is_instance_valid())
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn num(of: &Obj, name: &str) -> f64 {
    real(&of.get(name))
}
fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or_default()
}
fn put(of: &mut Obj, name: &str, value: f64) {
    of.set(name, &value.to_variant());
}
fn asked(of: &Obj, name: &str) -> Option<Variant> {
    let asks = of.get(name).try_to::<Callable>().ok()?;
    asks.is_valid().then(|| asks.call(&[]))
}

/// The questions a director's own class may answer instead of the ones here.
static ASKED: Stock = Stock::new(
    "gs_vote_director.gd",
    &[
        "_ready_to_apply",
        "is_finishing_round",
        "_busy",
        "player_count",
        "_can_open",
    ],
);
const READY: u32 = 1;
const FINISHING: u32 = 2;
const BUSY: u32 = 4;
const COUNT: u32 = 8;
const CAN_OPEN: u32 = 16;

fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
}
fn whole(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}
fn size(list: &Variant) -> i64 {
    list.try_to::<AnyArray>().map_or(0, |l| l.len() as i64)
}

/// The game whose stock method `key` of `director` is, with that method's name: its answer is read from the game's own
/// callable instead of through the script.
fn wrapper(director: &Obj, key: &str) -> Option<(Obj, String)> {
    static TIMED: Stock = Stock::new("gs_vote_timed_game.gd", &["_voters", "_player_count"]);
    static WRAPPED: Stock = Stock::new("gs_vote_round_game.gd", &["_voters", "_round_playing"]);
    static DELIVERY: Stock = Stock::new("dd_vote.gd", &["_round_playing"]);
    static ZOMBIES: Stock = Stock::new("zz_vote.gd", &["_round_playing"]);
    let asks = director.get(key).try_to::<Callable>().ok()?;
    // A lambda or a bound callable has no stock method to recognise.
    if asks.is_custom() || !asks.is_valid() {
        return None;
    }
    let method = asks.method_name()?.to_string();
    let game = asks.object()?;
    let stock = match method.as_str() {
        "_voters" => {
            TIMED.extends(&game) && TIMED.own(&game) & 1 == 0
                || WRAPPED.extends(&game) && WRAPPED.own(&game) & 1 == 0
        }
        "_round_playing" => {
            WRAPPED.extends(&game) && WRAPPED.own(&game) & 2 == 0
                || DELIVERY.extends(&game) && DELIVERY.own(&game) == 0
                || ZOMBIES.extends(&game) && ZOMBIES.own(&game) == 0
        }
        "_player_count" => TIMED.extends(&game) && TIMED.own(&game) == 0,
        _ => false,
    };
    stock.then_some((game, method))
}

/// The size of `voters_fn`'s list, or None without one.
fn listed(director: &Obj) -> Option<i64> {
    if let Some((game, _)) = wrapper(director, "voters_fn") {
        return Some(asked(&game, "voters_fn").map_or(0, |list| size(&list)));
    }
    if let Some(racing) = racing(director, "voters_fn") {
        return Some(racing);
    }
    asked(director, "voters_fn").map(|list| size(&list))
}
/// How many vote when `key` of `director` is the stock `_voters` of Airdrift's map vote.
fn racing(director: &Obj, key: &str) -> Option<i64> {
    let asks = director.get(key).try_to::<Callable>().ok()?;
    if asks.is_custom() || asks.method_name()? != "_voters" {
        return None;
    }
    hosts::racers(&asks.object()?)
}
/// What `round_in_progress_fn` answers, or None without one. A game that hands on its host's callable says true
/// without one.
fn round_on(director: &Obj) -> Option<bool> {
    let asks = |of: &Obj| asked(of, "round_in_progress_fn").map(|playing| playing.booleanize());
    match wrapper(director, "round_in_progress_fn") {
        Some((game, _)) => Some(asks(&game).unwrap_or(true)),
        None => asks(director),
    }
}
/// `_ballot_may_open` of a game that overrides it: Buses From Hell's own is answered here, any other class is asked.
fn may_open(game: &mut Obj) -> bool {
    if BOWLS.extends(game)
        && BOWLS.own(game) & MAY_OPEN == 0
        && let Some(director) = obj(game, "director")
        && DIRECTOR.extends(&director)
        && DIRECTOR.own(&director) == 0
    {
        return !director.get("_current_id").stringify().is_empty();
    }
    game.call("_ballot_may_open", &[]).booleanize()
}
/// What `player_count_fn` answers, or None without one.
fn counted(director: &Obj) -> Option<i64> {
    if let Some((game, method)) = wrapper(director, "player_count_fn")
        && method == "_player_count"
    {
        let own = asked(&game, "player_count_fn").map(|count| whole(&count));
        return own.or_else(|| Some(asked(&game, "voters_fn").map_or(0, |list| size(&list))));
    }
    asked(director, "player_count_fn").map(|count| whole(&count))
}
/// How many may vote now: `voters_fn`'s list, else the players.
fn voters(director: &Obj) -> i64 {
    listed(director)
        .or_else(|| counted(director))
        .unwrap_or_default()
}
/// The director's `player_count`: `player_count_fn`, else the size of `voters_fn`'s list.
fn players(director: &mut Obj) -> i64 {
    if ASKED.own(director) & COUNT != 0 {
        return whole(&director.call("player_count", &[]));
    }
    counted(director)
        .or_else(|| listed(director))
        .unwrap_or_default()
}

/// Whether the clock has run out and the change waits for the round in progress to end.
fn finishing(director: &Obj) -> bool {
    /// `GSVoteRules.TimeUp.FINISH_ROUND`.
    const FINISH_ROUND: i64 = 1;
    let Some(rules) = obj(director, "rules") else {
        return false;
    };
    if int(&rules, "time_up") != FINISH_ROUND
        || !flag(director, "round_based")
        || !obj(director, "clock").is_some_and(|clock| flag(&clock, "_expired"))
        || flag(director, "_round_ended_since_expiry")
        || round_on(director) == Some(false)
    {
        return false;
    }
    let reason = director.get("_expired_reason").stringify().to_string();
    if reason != "time" && reason != "score" {
        return false;
    }
    let most = num(&rules, "finish_round_max_sec");
    most <= 0.0 || num(director, "_since_expiry") < most
}

/// `GSVoteDirector.is_finishing_round`, through a game's own when it has one.
pub(crate) fn round_finishing(director: &Obj) -> bool {
    if ASKED.own(director) & FINISHING != 0 {
        director
            .clone()
            .call("is_finishing_round", &[])
            .booleanize()
    } else {
        finishing(director)
    }
}

/// Whether the moment the pending change waits for has arrived.
fn ready(director: &mut Obj) -> bool {
    if round_finishing(director) {
        return false;
    }
    let clock = obj(director, "clock");
    let expired = clock.as_ref().is_some_and(|clock| flag(clock, "_expired"));
    // `GSVoteRules.Apply`. END_OF_ROUND is driven by `note_round_end`: a round that never ends keeps its winner pending.
    match int(director, "_pending_moment") {
        1 => expired && clock.is_some_and(|clock| int(&clock, "round_limit") <= 0),
        2 => expired,
        _ => true,
    }
}

/// Whether a ballot that fell due could open now, so the script is only asked to open one that can.
fn can_open(director: &mut Obj, rules: &Obj) -> bool {
    let own = ASKED.own(director);
    let busy = if own & BUSY != 0 {
        director.call("_busy", &[]).booleanize()
    } else {
        asked(director, "busy_fn").is_some_and(|busy| busy.booleanize())
    };
    !busy
        && (own & CAN_OPEN != 0
            || obj(director, "source").is_some()
                && players(director) >= int(rules, "min_players_to_vote"))
}

/// The pseudo-options, as bits.
const EXTEND: i64 = 1;
const KEEP: i64 = 2;
const ABSTAIN: i64 = 4;
/// `GSVoteBallot`'s ids for them in the order they are listed, with what a player reads.
const PSEUDO: [(i64, &str, &str); 3] = [
    (EXTEND, "__extend__", "Extend"),
    (KEEP, "__keep__", "Don't change"),
    (ABSTAIN, "__abstain__", "No vote"),
];
/// `GSVoteBallotView`'s limits.
const MAX_OPTIONS: usize = 32;
const MAX_VOTERS: usize = 64;
const MAX_LABEL: usize = 48;
const MAX_AVATAR: usize = 512;

/// The pseudo-options `ballot` (a `GSVoteBallot`) offers.
fn offered(ballot: &Obj) -> i64 {
    let Some(rules) = obj(ballot, "rules") else {
        return 0;
    };
    let first = int(ballot, "runoffs_held") == 0;
    let early = flag(ballot, "early") && flag(&rules, "early_vote_keep");
    let mut bits = 0;
    if flag(&rules, "include_extend")
        && flag(ballot, "extend_available")
        && !early
        && (first || flag(ballot, "_runoff_extend"))
    {
        bits |= EXTEND;
    }
    if (flag(&rules, "include_keep") || early) && (first || flag(ballot, "_runoff_keep")) {
        bits |= KEEP;
    }
    if flag(&rules, "include_abstain") {
        bits |= ABSTAIN;
    }
    bits
}

/// The choices on `ballot`, in order.
fn choices(ballot: &Obj) -> Vec<Obj> {
    let list = ballot.get("options").try_to::<AnyArray>();
    list.map_or_else(
        |_| Vec::new(),
        |list| {
            list.iter_shared()
                .filter_map(|choice| choice.try_to::<Obj>().ok())
                .collect()
        },
    )
}

/// The ids on `ballot`: as a player sees them when `shown`, else the ones a vote counts toward, choices first.
fn ids(ballot: &Obj, shown: bool) -> Vec<StringName> {
    let bits = offered(ballot);
    let pseudo = PSEUDO
        .iter()
        .filter(|(bit, ..)| bits & bit != 0 && (shown || *bit != ABSTAIN))
        .map(|(_, id, _)| StringName::from(*id));
    let own = choices(ballot).into_iter().map(|choice| {
        choice
            .get("id")
            .try_to_relaxed::<StringName>()
            .unwrap_or_default()
    });
    let first = shown && obj(ballot, "rules").is_some_and(|r| flag(&r, "pseudo_options_first"));
    if first {
        pseudo.chain(own).collect()
    } else {
        own.chain(pseudo).collect()
    }
}

/// The counts of `ballot` by id, options nobody chose included. Approval counts every entry, the rest the first.
fn count(ballot: &Obj) -> VarDictionary {
    /// `GSVoteRules.Method.APPROVAL`.
    const APPROVAL: i64 = 3;
    let mut counts = VarDictionary::new();
    for id in ids(ballot, false) {
        counts.set(&id.to_variant(), &0.0_f64.to_variant());
    }
    let approval = obj(ballot, "rules").is_some_and(|rules| int(&rules, "method") == APPROVAL);
    let weights = any_dict::element(&ballot.get("weights"));
    for (voter, chosen) in any_dict::element(&ballot.get("ballots")).iter_shared() {
        let Ok(chosen) = chosen.try_to::<AnyArray>() else {
            continue;
        };
        let weight = weights.get(&voter).map_or(1.0, |w| real(&w));
        let entries = if approval { chosen.len() } else { 1 };
        for id in chosen.iter_shared().take(entries) {
            let sum = counts.get(&id).map_or(0.0, |sum| real(&sum)) + weight;
            counts.set(&id, &sum.to_variant());
        }
    }
    counts
}

fn text(of: &Obj, name: &str) -> String {
    of.get(name).stringify().to_string()
}
fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// A name as a ballot shows it, marked when it is unofficial.
fn marked(rules: Option<&Obj>, name: String, official: bool) -> String {
    let marker = rules.map_or_else(String::new, |rules| text(rules, "unofficial_marker"));
    if official || marker.is_empty() {
        name
    } else if marker.contains("%s") {
        marker.replace("%s", &name)
    } else {
        name + &marker
    }
}

/// `choice` (a `GSVoteChoice`) as a ballot shows it: "Name [Pack]", marked when it is unofficial.
fn shown_name(rules: Option<&Obj>, choice: &Obj) -> String {
    let mut name = text(choice, "display_name");
    if name.is_empty() {
        name = text(choice, "id");
    }
    let pack = text(choice, "pack_title");
    if !pack.is_empty() {
        name = format!("{name} [{pack}]");
    }
    marked(rules, name, flag(choice, "official"))
}

/// What a player reads for `id` on `director`'s ballot, pseudo-options included.
fn label(director: &Obj, id: &StringName) -> String {
    let plain = id.to_string();
    if let Some((_, _, words)) = PSEUDO.iter().find(|(_, pseudo, _)| *pseudo == plain) {
        return (*words).to_string();
    }
    let key = id.to_variant();
    let on_it = obj(director, "ballot")
        .and_then(|ballot| choices(&ballot).into_iter().find(|c| c.get("id") == key));
    let choice = on_it.or_else(|| {
        let found = obj(director, "source")?.call("find", &[key]);
        found.try_to::<Option<Obj>>().ok().flatten()
    });
    choice.map_or(plain, |choice| {
        shown_name(obj(director, "rules").as_ref(), &choice)
    })
}

/// `GSVoteBallotView.state_of`: the ballot `director` has open as a client draws it, or a closed one.
fn state(director: Option<&Obj>, people_fn: &Callable) -> VarDictionary {
    let mut out = VarDictionary::new();
    let open = director.and_then(|director| {
        let ballot = obj(director, "ballot").filter(|ballot| flag(ballot, "open"))?;
        Some((director, ballot, obj(director, "rules")?))
    });
    let Some((director, ballot, rules)) = open else {
        out.set("open", false);
        return out;
    };
    let counts = count(&ballot);
    let mut index = VarDictionary::new();
    let mut options = VarArray::new();
    for (at, id) in ids(&ballot, true).into_iter().take(MAX_OPTIONS).enumerate() {
        let key = id.to_variant();
        let mut row = VarDictionary::new();
        row.set("id", &id.to_string().to_variant());
        row.set("label", &cut(&label(director, &id), MAX_LABEL).to_variant());
        row.set("votes", counts.get(&key).map_or(0.0, |votes| real(&votes)));
        index.set(&key, &(at as i64).to_variant());
        options.push(&row.to_variant());
    }
    let left = if int(director, "state") == VOTING {
        num(director, "_vote_remaining")
    } else {
        0.0
    };
    let input = match int(&rules, "ballot_input") {
        0 => "numbers",
        1 => "pointer",
        _ => "both",
    };
    out.set("open", true);
    out.set("runoff", int(&ballot, "runoffs_held") > 0);
    out.set("seconds", snappedf(left, 0.1));
    out.set("input", input);
    // INSTANT_RUNOFF and APPROVAL take more than one entry.
    out.set("multi", matches!(int(&rules, "method"), 2 | 3));
    out.set("options", &options.to_variant());
    if !flag(&rules, "ballot_show_voters") {
        return out;
    }

    let mut named = VarDictionary::new();
    let mut people = VarDictionary::new();
    let asks = people_fn.is_valid();
    for (voter, chosen) in any_dict::element(&ballot.get("ballots")).iter_shared() {
        if named.len() >= MAX_VOTERS {
            break;
        }
        // An abstention is an empty ballot: answered, and nowhere on the board.
        let first = chosen
            .try_to::<AnyArray>()
            .ok()
            .and_then(|chosen| chosen.iter_shared().next());
        let Some(at) = first.and_then(|id| index.get(&id)) else {
            continue;
        };
        let key = voter.stringify();
        named.set(&key.to_variant(), &at);
        if !asks {
            continue;
        }
        let who = people_fn.call(&[StringName::from(&key).to_variant()]);
        if who.get_type() != VariantType::DICTIONARY {
            continue;
        }
        let who = any_dict::element(&who);
        let said = |field: &str, most: usize| {
            who.get(field)
                .map(|v| cut(&v.stringify().to_string(), most))
        };
        let name = said("name", MAX_LABEL).unwrap_or_else(|| cut(&key.to_string(), MAX_LABEL));
        let mut row = VarDictionary::new();
        row.set("name", &name.to_variant());
        row.set(
            "avatar",
            &said("avatar", MAX_AVATAR).unwrap_or_default().to_variant(),
        );
        people.set(&key.to_variant(), &row.to_variant());
    }
    out.set("voters", &named.to_variant());
    if !people.is_empty() {
        out.set("people", &people.to_variant());
    }
    out
}

/// `state` with the heading and the command of `feed` (a `GSVoteBallotFeed`).
fn headed(feed: &Obj, mut state: VarDictionary) -> VarDictionary {
    state.set("title", &feed.get("title"));
    state.set("command", &feed.get("command"));
    state
}

/// What `feed` would send now. Its own `people_fn` names the voters, else the director's.
fn current(feed: &Obj) -> VarDictionary {
    let director = obj(feed, "director");
    let people = |of: &Obj| {
        let asks = of.get("people_fn").try_to::<Callable>().ok();
        asks.filter(Callable::is_valid)
    };
    let people = people(feed)
        .or_else(|| director.as_ref().and_then(people))
        .unwrap_or_else(Callable::invalid);
    headed(feed, state(director.as_ref(), &people))
}

/// Reads a [`LAYOUTS`] vote's list again when it is no longer the one its ballot was made from.
fn layouts(game: &mut Obj) {
    let Some(source) = obj(game, "source") else {
        return;
    };
    let Some(wanted) = asked(game, "maps_fn").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    let had = source
        .get("entries")
        .try_to::<AnyArray>()
        .map_or(0, |entries| entries.len());
    if wanted.len() != had
        || i64::from(wanted.to_variant().hash_u32()) != int(game, "_layouts_hash")
    {
        game.call("refresh_maps", &[]);
    }
}

/// Whether two states draw the same ballot. The seconds are left out: a client counts them for itself.
fn same(a: &VarDictionary, b: &VarDictionary) -> bool {
    let drawn = |state: &VarDictionary| {
        let mut state = state.duplicate_shallow();
        state.remove("seconds");
        state.to_variant().hash_u32()
    };
    drawn(a) == drawn(b)
}

/// What the open ballot looked like when it was last asked about.
#[derive(PartialEq)]
struct Seen {
    ballot: InstanceId,
    runoffs: i64,
    ballots: u32,
    weights: u32,
    second: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVoteTick {
    /// The marks as written in the rules, and as `warn_marks()` reads them.
    text: PackedStringArray,
    marks: PackedFloat32Array,
    seen: Option<Seen>,
    /// Seconds until a due ballot that was refused is asked for again.
    retry: f64,
    /// Seconds since [`LAYOUTS`]' list was last compared.
    layouts_sec: f64,
}

/// How long a due ballot that could open and was still refused waits.
const RETRY_SEC: f64 = 1.0;

#[godot_api]
impl GSSimVoteTick {
    /// One tick of [param bans] (a `GSVoteBans`): its clock, and the end of a vote whose time ran out.
    #[func]
    pub(crate) fn ban(&self, mut bans: Obj, delta: f64) {
        crate::calls::hit("GSSimVoteTick.ban");
        let now = num(&bans, "_now") + delta;
        put(&mut bans, "_now", now);
        if !flag(&bans, "_open") {
            return;
        }
        let left = num(&bans, "_left") - delta;
        put(&mut bans, "_left", left);
        if left <= 0.0 {
            let why = "not enough yes votes in time".to_variant();
            bans.call("_finish", &[false.to_variant(), why]);
        }
    }

    /// One tick of [param director] (a `GSVoteDirector`) and its clock. No borrow is held across a script call, so a
    /// handler may open, close or extend.
    #[func(gd_self)]
    pub(crate) fn advance(mut this: Gd<Self>, mut director: Obj, delta: f64) {
        crate::calls::hit("GSSimVoteTick.advance");
        let Some(rules) = obj(&director, "rules") else {
            return;
        };
        if !flag(&rules, "enabled") || flag(&director, "hibernating") {
            return;
        }
        let cooldown = num(&director, "_cooldown_remaining");
        if cooldown > 0.0 {
            put(
                &mut director,
                "_cooldown_remaining",
                (cooldown - delta).max(0.0),
            );
        }
        let Some(mut clock) = obj(&director, "clock") else {
            return;
        };
        if flag(&clock, "_expired") {
            let since = num(&director, "_since_expiry") + delta;
            put(&mut director, "_since_expiry", since);
        }
        if flag(&director, "_rtv_recount") {
            director.set("_rtv_recount", &false.to_variant());
            if matches!(int(&director, "state"), RUNNING | PENDING) {
                let here = players(&mut director);
                clock.call("recount_rtv", &[here.to_variant()]);
            }
        }
        match int(&director, "state") {
            VOTING => Self::vote(&mut director, &rules, delta),
            COUNTDOWN => {
                let left = num(&director, "_countdown_remaining") - delta;
                put(&mut director, "_countdown_remaining", left);
                let whole = (left.ceil() as i64).max(0);
                if left <= 0.0 || int(&director, "_countdown_last") > whole {
                    director.call("_advance_countdown", &[whole.to_variant()]);
                }
            }
            PENDING => {
                let left = (num(&director, "_pending_delay") - delta).max(0.0);
                put(&mut director, "_pending_delay", left);
                if left <= 0.0 {
                    let now = if ASKED.own(&director) & READY != 0 {
                        director.call("_ready_to_apply", &[]).booleanize()
                    } else {
                        ready(&mut director)
                    };
                    if now {
                        director.call("_do_change", &[]);
                    }
                }
            }
            RUNNING
                if flag(&director, "_vote_due_pending")
                    && num(&director, "_cooldown_remaining") <= 0.0 =>
            {
                let wait = this.bind().retry - delta;
                this.bind_mut().retry = wait.max(0.0);
                if wait <= 0.0 && can_open(&mut director, &rules) {
                    let reason = director.get("_vote_due_reason");
                    let opened = director.call("start_vote", &[reason]);
                    if opened.try_to::<Obj>().is_ok_and(|r| flag(&r, "ok")) {
                        director.set("_vote_due_pending", &false.to_variant());
                    } else {
                        this.bind_mut().retry = RETRY_SEC;
                    }
                }
            }
            _ => {}
        }
        // The clock runs during a vote as well: a ballot that takes thirty seconds takes them off what is left.
        if let Some(clock) = obj(&director, "clock") {
            Self::advance_clock(this, clock, delta);
        }
    }

    /// One tick of [param clock] (a `GSVoteClock`): its seconds, its warning marks, the ballot falling due and the end.
    #[func(gd_self)]
    fn advance_clock(mut this: Gd<Self>, mut clock: Obj, delta: f64) {
        crate::calls::hit("GSSimVoteTick.advance_clock");
        if !flag(&clock, "running") || flag(&clock, "_expired") {
            return;
        }
        let elapsed = num(&clock, "elapsed") + delta;
        put(&mut clock, "elapsed", elapsed);
        // With no time limit only the elapsed time counts: the rock-the-vote delay is measured against it.
        if num(&clock, "duration") <= 0.0 {
            return;
        }
        let Some(mut rules) = obj(&clock, "rules") else {
            return;
        };
        let mut left = (num(&clock, "remaining") - delta).max(0.0);
        put(&mut clock, "remaining", left);

        let text = rules
            .get("warn_at_sec")
            .try_to::<PackedStringArray>()
            .unwrap_or_default();
        if this.bind().text != text {
            let marks = rules.call("warn_marks", &[]);
            let mut me = this.bind_mut();
            me.marks = marks.try_to().unwrap_or_default();
            me.text = text;
        }
        let marks = this.bind().marks.clone();
        for mark in marks.as_slice().iter().map(|m| f64::from(*m)) {
            if left > mark {
                continue;
            }
            let Ok(mut warned) = clock.get("_warned").try_to::<VarDictionary>() else {
                break;
            };
            if !warned.contains_key(mark) {
                warned.set(mark, true);
                clock.emit_signal("warning", &[left.to_variant()]);
                left = num(&clock, "remaining");
            }
        }

        let time = StringName::from("time").to_variant();
        if !flag(&clock, "_vote_due") {
            let share = num(&rules, "vote_lead_fraction");
            let duration = num(&clock, "duration");
            let lead = if share > 0.0 && duration > 0.0 {
                duration * share
            } else {
                num(&rules, "vote_lead_sec")
            };
            if left <= lead {
                clock.call("_fire_vote_due", std::slice::from_ref(&time));
                left = num(&clock, "remaining");
            }
        }
        if left <= 0.0 {
            clock.call("_fire", &[time]);
        }
    }

    /// One tick of [param game], a `GSVoteTimedGame`: its director, its ballot's feed, and the clock a client counts on.
    #[func(gd_self)]
    pub(crate) fn timed_game(this: Gd<Self>, mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimVoteTick.timed_game");
        let Some(director) = obj(&game, "director") else {
            return;
        };
        Self::advance(this, director, delta);
        Self::feed(&game);
        let now = num(&game, "_clock_time") + delta;
        put(&mut game, "_clock_time", now);
        let Some(view) = obj(&game, "clock_view") else {
            return;
        };
        if Self::out_of_date(&view, obj(&game, "director"), now) {
            game.call("_send_clock", &[]);
        }
    }

    /// One tick of [param game], a `GSVoteRoundGame`: its director, its ballot's feed, the game's own work and the
    /// seconds this map ran, until its ballot is due.
    #[func(gd_self)]
    pub(crate) fn round_game(mut this: Gd<Self>, mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimVoteTick.round_game");
        let Some(director) = obj(&game, "director") else {
            return;
        };
        Self::advance(this.clone(), director, delta);
        Self::feed(&game);
        if LAYOUTS.extends(&game) {
            let since = this.bind().layouts_sec + delta;
            let due = since >= LAYOUTS_SEC;
            this.bind_mut().layouts_sec = if due { 0.0 } else { since };
            if due {
                layouts(&mut game);
            }
        }
        let own = ROUND.own(&game);
        if own & TICKED != 0 {
            game.call("_ticked", &[delta.to_variant()]);
        }
        if own & MAY_OPEN != 0 && !may_open(&mut game) {
            return;
        }
        if obj(&game, "director").is_none_or(|d| flag(&d, "hibernating")) {
            return;
        }
        let ran = num(&game, "_on_map_sec") + delta;
        put(&mut game, "_on_map_sec", ran);
        if flag(&game, "_opened_this_map") || ran < num(&game, "open_after_sec") {
            return;
        }
        if asked(&game, "due_fn").is_none_or(|due| due.booleanize()) {
            game.call("_open_ballot", &[]);
        }
    }

    /// One look at [param feed] (a `GSVoteBallotFeed`), whose watch this is: its state is sent when the ballot moved or
    /// one closed.
    #[func(gd_self)]
    pub(crate) fn poll(mut this: Gd<Self>, mut feed: Obj) {
        crate::calls::hit("GSSimVoteTick.poll");
        let Some(director) = obj(&feed, "director") else {
            return;
        };
        let sends = feed.get("send_fn").try_to::<Callable>().ok();
        let Some(send) = sends.filter(Callable::is_valid) else {
            return;
        };
        let moved = this.bind_mut().ballot_moved(director);
        let closed = any_dict::element(&feed.get("_closed"));
        if !moved && closed.is_empty() {
            return;
        }
        let mut state = current(&feed);
        if !closed.is_empty() {
            // A runoff closes one ballot and opens the next inside one tick: only a ballot that is really gone says
            // what won.
            if !state.get("open").is_some_and(|open| open.booleanize()) {
                state = headed(&feed, closed.duplicate_shallow());
            }
            feed.set("_closed", &VarDictionary::new().to_variant());
        }
        let last = any_dict::element(&feed.get("_last"));
        if !last.is_empty() && same(&state, &last) {
            return;
        }
        feed.set("_last", &state.to_variant());
        send.call(&[state.to_variant()]);
    }

    /// What [param feed] (a `GSVoteBallotFeed`) would send now, its heading and command included.
    #[func(gd_self)]
    fn feed_state(_this: Gd<Self>, feed: Obj) -> VarDictionary {
        crate::calls::hit("GSSimVoteTick.feed_state");
        current(&feed)
    }

    /// The ballot [param director] has open as a client draws it, or a closed one when it has none or is null.
    #[func(gd_self)]
    fn ballot_state(_this: Gd<Self>, director: Option<Obj>, people_fn: Callable) -> VarDictionary {
        crate::calls::hit("GSSimVoteTick.ballot_state");
        state(director.as_ref(), &people_fn)
    }

    /// The counts of [param ballot] (a `GSVoteBallot`) by id, options nobody chose included.
    #[func(gd_self)]
    fn tally(_this: Gd<Self>, ballot: Obj) -> VarDictionary {
        crate::calls::hit("GSSimVoteTick.tally");
        count(&ballot)
    }

    /// The pseudo-options [param ballot] offers: 1 extend, 2 keep, 4 abstain.
    #[func(gd_self)]
    fn offers(_this: Gd<Self>, ballot: Obj) -> i64 {
        crate::calls::hit("GSSimVoteTick.offers");
        offered(&ballot)
    }

    /// The ids on [param ballot]: in the order a player sees them when [param shown], else the ones a vote counts
    /// toward, choices first.
    #[func(gd_self)]
    fn option_ids(_this: Gd<Self>, ballot: Obj, shown: bool) -> Array<StringName> {
        crate::calls::hit("GSSimVoteTick.option_ids");
        ids(&ballot, shown).into_iter().collect()
    }

    /// What a player reads for [param id] on [param director]'s ballot, pseudo-options included.
    #[func(gd_self)]
    fn option_label(_this: Gd<Self>, director: Obj, id: StringName) -> GString {
        crate::calls::hit("GSSimVoteTick.option_label");
        GString::from(&label(&director, &id))
    }

    /// [param choice] (a `GSVoteChoice`) as a ballot under [param rules] shows it.
    #[func(gd_self)]
    fn ballot_name(_this: Gd<Self>, rules: Option<Obj>, choice: Obj) -> GString {
        crate::calls::hit("GSSimVoteTick.ballot_name");
        GString::from(&shown_name(rules.as_ref(), &choice))
    }

    /// Whether [param director]'s clock has run out and its change waits for the round in progress to end.
    #[func(gd_self)]
    pub(crate) fn finishing_round(_this: Gd<Self>, director: Obj) -> bool {
        crate::calls::hit("GSSimVoteTick.finishing_round");
        finishing(&director)
    }

    /// Whether the moment [param director]'s pending change waits for has arrived.
    #[func(gd_self)]
    fn ready_to_apply(_this: Gd<Self>, mut director: Obj) -> bool {
        crate::calls::hit("GSSimVoteTick.ready_to_apply");
        ready(&mut director)
    }

    /// How many may vote on [param director]'s ballot now.
    #[func(gd_self)]
    fn eligible(_this: Gd<Self>, director: Obj) -> i64 {
        crate::calls::hit("GSSimVoteTick.eligible");
        voters(&director)
    }

    /// Whether what [param view] (a `GSVoteClockView`) shows at [param now] no longer matches the clock of
    /// [param director], which may be null.
    #[func]
    fn view_stale(&self, view: Obj, director: Option<Obj>, now: f64) -> bool {
        crate::calls::hit("GSSimVoteTick.view_stale");
        Self::out_of_date(&view, director, now)
    }

    /// Whether what [param view] (a `GSVoteClockView`) shows at [param now] no longer matches [param director]'s clock.
    /// [param counts] is whether that clock ends anything under the rules.
    #[func]
    fn stale(&self, view: Obj, clock: Obj, counts: bool, now: f64) -> bool {
        crate::calls::hit("GSSimVoteTick.stale");
        Self::moved_on(&view, &clock, counts, now)
    }

    /// Whether [param director]'s ballot may draw differently than at the last call: opened, closed, a vote cast, moved
    /// or withdrawn, or a whole second gone, which is how often names and labels are looked at again.
    #[func]
    fn ballot_moved(&mut self, director: Obj) -> bool {
        crate::calls::hit("GSSimVoteTick.ballot_moved");
        let ballot = obj(&director, "ballot").filter(|b| flag(b, "open"));
        let now = ballot.map(|b| Seen {
            ballot: b.instance_id(),
            runoffs: int(&b, "runoffs_held"),
            ballots: b.get("ballots").hash_u32(),
            weights: b.get("weights").hash_u32(),
            second: num(&director, "_vote_remaining").ceil() as i64,
        });
        let moved = now != self.seen;
        self.seen = now;
        moved
    }

    /// Forgets the ballot, so the next [method ballot_moved] of an open one is true.
    #[func]
    fn forget_ballot(&mut self) {
        crate::calls::hit("GSSimVoteTick.forget_ballot");
        self.seen = None;
    }
}

impl GSSimVoteTick {
    /// [method poll] of a game's feed, by the feed's own watch.
    fn feed(game: &Obj) {
        let Some(feed) = obj(game, "feed") else {
            return;
        };
        let watch = feed.get("_watch").try_to::<Option<Gd<Self>>>();
        if let Some(watch) = watch.ok().flatten() {
            Self::poll(watch, feed);
        }
    }

    /// [method view_stale]: never told, or told of a clock that is gone, or [method moved_on].
    fn out_of_date(view: &Obj, director: Option<Obj>, now: f64) -> bool {
        if !flag(view, "known") {
            return true;
        }
        let director = director.filter(|d| d.is_instance_valid());
        let held = director.and_then(|d| Some((obj(&d, "clock")?, obj(&d, "rules")?)));
        let Some((clock, rules)) = held else {
            return flag(view, "has_clock") || flag(view, "running");
        };
        let counts = flag(&rules, "enabled") && int(&rules, "trigger") != MANUAL;
        Self::moved_on(view, &clock, counts, now)
    }

    /// [method stale].
    fn moved_on(view: &Obj, clock: &Obj, counts: bool, now: f64) -> bool {
        let shown = counts && num(clock, "duration") > 0.0;
        let runs = shown && flag(clock, "running") && !flag(clock, "_expired");
        if shown != flag(view, "has_clock") || runs != flag(view, "running") {
            return true;
        }
        if !shown {
            return false;
        }
        let age = now - num(view, "_at");
        if runs && age >= RESYNC {
            return true;
        }
        let mut seen = num(view, "seconds_left");
        if runs {
            seen = (seen - age.max(0.0)).max(0.0);
        }
        (num(clock, "remaining").max(0.0).ceil() - seen).abs() > STALE_TOLERANCE
    }

    /// An open ballot's tick: its time, who may vote, the running tally, and its close.
    fn vote(director: &mut Obj, rules: &Obj, delta: f64) {
        let left = (num(director, "_vote_remaining") - delta).max(0.0);
        put(director, "_vote_remaining", left);
        let eligible = voters(director).max(1);
        if let Some(mut ballot) = obj(director, "ballot") {
            ballot.set("eligible", &eligible.to_variant());
        }
        let every = num(rules, "announce_interval_sec");
        if every > 0.0 {
            let next = num(director, "_announce_countdown") - delta;
            put(
                director,
                "_announce_countdown",
                if next <= 0.0 { every } else { next },
            );
            if next <= 0.0
                && let Some(ballot) = obj(director, "ballot")
            {
                let tally = count(&ballot).to_variant();
                director.emit_signal("tally_updated", &[tally]);
            }
        }
        let full = flag(rules, "close_when_all_voted")
            && obj(director, "ballot").is_some_and(|ballot| {
                let cast = ballot.get("ballots").try_to::<AnyDictionary>();
                let eligible = int(&ballot, "eligible");
                eligible > 0 && cast.is_ok_and(|cast| cast.len() as i64 >= eligible)
            });
        if full || num(director, "_vote_remaining") <= 0.0 {
            director.call("close_vote", &[]);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimVoteDirectorNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimVoteDirectorNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Ok(clock) = node.get("_native_tick").try_to::<Gd<GSSimVoteTick>>() {
            GSSimVoteTick::advance(clock, node, delta);
        }
    }
}
