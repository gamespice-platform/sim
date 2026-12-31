//! `GSSimVoteTick`: a vote's whole tick (gs-vote): its director's timers, its clock with the warning marks, whether a
//! client's clock went stale and whether the open ballot changed. The numbers stay the script's own fields, read and
//! written back here; a script method runs only when something is due.

use godot::prelude::*;

use crate::stock::Stock;

type Obj = Gd<Object>;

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
    let v = of.get(name);
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or_default() as f64)
}
fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to::<i64>().unwrap_or_default()
}
fn put(of: &mut Obj, name: &str, value: f64) {
    of.set(name, &value.to_variant());
}
fn asked(of: &Obj, name: &str) -> Option<Variant> {
    let asks = of.get(name).try_to::<Callable>().ok()?;
    asks.is_valid().then(|| asks.call(&[]))
}

/// How many may vote now: `voters_fn`'s list, else the players.
fn voters(director: &Obj) -> i64 {
    match asked(director, "voters_fn") {
        Some(list) => list.try_to::<AnyArray>().map_or(0, |l| l.len() as i64),
        None => players(director),
    }
}
/// `player_count_fn`, asked of a director without `voters_fn`.
fn players(director: &Obj) -> i64 {
    let count = asked(director, "player_count_fn").unwrap_or_default();
    count
        .try_to::<i64>()
        .unwrap_or_else(|_| count.try_to::<f64>().unwrap_or_default() as i64)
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
}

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
    pub(crate) fn advance(this: Gd<Self>, mut director: Obj, delta: f64) {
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
                let players = director.call("player_count", &[]);
                clock.call("recount_rtv", &[players]);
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
                if left <= 0.0 && director.call("_ready_to_apply", &[]).booleanize() {
                    director.call("_do_change", &[]);
                }
            }
            RUNNING
                if flag(&director, "_vote_due_pending")
                    && num(&director, "_cooldown_remaining") <= 0.0
                    && !director.call("_busy", &[]).booleanize() =>
            {
                let reason = director.get("_vote_due_reason");
                let opened = director.call("start_vote", &[reason]);
                if opened.try_to::<Obj>().is_ok_and(|r| flag(&r, "ok")) {
                    director.set("_vote_due_pending", &false.to_variant());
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
    pub(crate) fn round_game(this: Gd<Self>, mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimVoteTick.round_game");
        let Some(director) = obj(&game, "director") else {
            return;
        };
        Self::advance(this, director, delta);
        Self::feed(&game);
        let own = ROUND.own(&game);
        if own & TICKED != 0 {
            game.call("_ticked", &[delta.to_variant()]);
        }
        if own & MAY_OPEN != 0 && !game.call("_ballot_may_open", &[]).booleanize() {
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
        let sends = feed.get("send_fn").try_to::<Callable>();
        if !sends.is_ok_and(|send| send.is_valid()) {
            return;
        }
        let moved = this.bind_mut().ballot_moved(director);
        if moved || feed.get("_closed").booleanize() {
            feed.call("_send", &[]);
        }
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
                && let Some(mut ballot) = obj(director, "ballot")
            {
                let tally = ballot.call("tally", &[]);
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
