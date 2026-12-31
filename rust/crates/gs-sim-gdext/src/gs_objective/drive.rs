//! [`GSSimObjectiveTick`]: `GSObjectiveManager`'s and `GSObjectiveCtf`'s tick around [`GSSimObjectives::run_tick`]: what a
//! step said goes out as the objective's own signals, and a script is called only for a hook it overrides.

mod events;
use std::cell::{Cell, RefCell};

use super::own::{self, HOLDOUT};
use super::whole;
use crate::objective::{GSSimObjectives, Said, place};
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;

/// `GSSimWorld.step_flags`' bit for "the flag before this place has progress to tell".
const PROGRESSED: i64 = 1 << 16;
/// `GSObjectiveDef.Kind.FLAG`.
const FLAG: i64 = 3;
/// `GSObjectiveFlag.State.CARRIED`.
const CARRIED: i64 = 1;

const ADVANCE: u32 = 1;
const FLAGS: u32 = 2;
const LIVE: u32 = 4;
static MANAGER: Stock = Stock::new(
    "gs_objective_manager.gd",
    &["advance", "advance_flags", "set_live"],
);
static CTF: Stock = Stock::new("gs_objective_ctf.gd", &["advance"]);

/// A set as it was when it was read: which, its objectives' overrides, and whether its script is the addon's own.
#[derive(Default)]
struct Attached {
    set: i64,
    revision: i64,
    sim: Option<Gd<GSSimObjectives>>,
    own: PackedByteArray,
    stock: bool,
}

/// What [`GSSimObjectiveTick::steps_flags`] was answered for: set, revision, presence, rules.
type Asked = (i64, i64, i64, i64);

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimObjectiveTick {
    attached: RefCell<Attached>,
    flags: Cell<(Asked, bool)>,
    /// The presence last seen, and whether its script is a game's own.
    presence: Cell<(i64, bool)>,
}

/// One manager's tick: what every step of it reads.
struct Turn {
    set: Gd<Object>,
    presence: Gd<Object>,
    rules: Gd<Object>,
    tick: i64,
}

fn object(of: &Gd<Object>, property: &str) -> Option<Gd<Object>> {
    of.get(property)
        .try_to::<Gd<Object>>()
        .ok()
        .filter(Gd::is_instance_valid)
}

fn list(of: &Gd<Object>, property: &str) -> AnyArray {
    of.get(property)
        .try_to()
        .unwrap_or_else(|_| VarArray::new().upcast_any_array())
}

/// Keep the set's typed list and its length stamp together. A fresh list is
/// needed after a rebuild because the previous one can still be held by a caller.
fn set_flags(set: &Gd<Object>) -> Option<AnyArray> {
    static SET: Stock = Stock::new("gs_objective_set.gd", &["flags"]);
    if !SET.extends(set) || SET.own(set) != 0 {
        return set.clone().call("flags", &[]).try_to().ok();
    }
    let all = list(set, "objectives");
    let cached = list(set, "_flags");
    if int(set, "_flags_of") == all.len() as i64 {
        return Some(cached);
    }
    static FLAG_CLASS: Stock = Stock::new("gs_objective_flag.gd", &[]);
    let next = cached.duplicate_shallow();
    let mut selected = VarArray::new();
    for value in all.iter_shared() {
        if let Ok(obj) = value.try_to::<Gd<Object>>()
            && FLAG_CLASS.extends(&obj)
        {
            selected.push(&value);
        }
    }
    let mut set = set.clone();
    let mut typed = next.to_variant();
    typed.call("assign", &vslice![selected]);
    set.set("_flags", &typed);
    set.set("_flags_of", &(all.len() as i64).to_variant());
    Some(next)
}

pub(crate) fn flags_of(ctf: &mut Gd<Object>) -> Option<AnyArray> {
    static CTF_FLAGS: Stock = Stock::new("gs_objective_ctf.gd", &["flags"]);
    if !CTF_FLAGS.extends(ctf) || CTF_FLAGS.own(ctf) != 0 {
        return ctf.call("flags", &[]).try_to().ok();
    }
    set_flags(&object(&object(ctf, "manager")?, "objectives")?)
}

fn int(of: &Gd<Object>, property: &str) -> i64 {
    whole(of.get(property))
}

fn yes(of: &Gd<Object>, property: &str) -> bool {
    of.get(property).booleanize()
}

fn id(of: &Gd<Object>) -> i64 {
    of.instance_id().to_i64()
}

/// Whether `of`'s script is the addon's `file` itself, not one that extends it.
fn is_stock(of: &Gd<Object>, file: &str) -> bool {
    let script = of.get_script().and_then(|s| s.try_cast::<Script>().ok());
    script.is_some_and(|s| s.get_path().to_string().rsplit('/').next() == Some(file))
}

fn turn(manager: &Gd<Object>, tick: i64) -> Option<Turn> {
    let set = object(manager, "objectives")?;
    if !yes(manager, "authoritative") {
        return None;
    }
    Some(Turn {
        set,
        presence: object(manager, "presence")?,
        rules: object(manager, "rules")?,
        tick,
    })
}

/// Whether `team` holds every unlocked objective of `set`, of which there is one.
fn owns_everything(set: &Gd<Object>, team: i64) -> bool {
    let mut any = false;
    for obj in list(set, "objectives").iter_shared() {
        let Ok(obj) = obj.try_to::<Gd<Object>>() else {
            continue;
        };
        if yes(&obj, "locked") {
            continue;
        }
        any = true;
        if int(&obj, "owner_team") != team {
            return false;
        }
    }
    any
}

/// What an objective's `event` signal carries for `said`. `captured`: a capture was said in the same step.
fn data(obj: &Gd<Object>, said: &Said, captured: bool) -> VarDictionary {
    let by = &said.by;
    match said.what {
        "dropped" => {
            let mut d = vdict! { "by" => by, "at" => said.at };
            if own::kind(obj) == own::FLAG {
                d.set("returns_in", int(obj, "return_left"));
            }
            d
        }
        // A captured flag comes home from its carrier, any other from the ground.
        "returned" => {
            let from = if captured { by.clone() } else { GString::new() };
            vdict! { "by" => by, "from" => &from }
        }
        "taken" => vdict! { "by" => by, "team" => said.team },
        "captured" => vdict! { "by" => by, "team" => said.team, "total" => said.value as i64 },
        "planted" => {
            let site = object(obj, "def").map_or_else(GString::new, |d| d.get("id").stringify());
            vdict! { "by" => by, "at" => said.at, "site" => &site }
        }
        "exploded" => vdict! { "at" => said.at, "by" => by },
        "defused" => vdict! { "by" => by, "kit" => said.value > 0.0 },
        "plant_cancelled" | "defuse_cancelled" => {
            vdict! { "by" => by, "reason" => &GString::from(said.reason) }
        }
        "checkpoint" => {
            let length = object(obj, "def")
                .map(|mut d| events::length(&mut d))
                .unwrap_or_default();
            let fraction = said.value / length.max(0.0001);
            vdict! { "at" => said.value, "fraction" => fraction, "team" => said.team }
        }
        "released" => {
            vdict! { "follower" => &said.follower, "reason" => &GString::from(said.reason) }
        }
        "rescued" => {
            vdict! { "follower" => &said.follower, "by" => by, "total" => said.value as i64 }
        }
        _ => vdict! { "by" => by },
    }
}

/// `said` as the objective's own signal.
fn say(obj: &mut Gd<Object>, said: &Said, presence: &Gd<Object>, captured: bool) {
    let team = said.team.to_variant();
    let by = said.by.to_variant();
    let _ = match said.what {
        "completed" => {
            let area = (own::kind(obj) == HOLDOUT)
                .then(|| object(&object(obj, "def")?, "area"))
                .flatten();
            // A holdout is held by nobody in particular: whoever stands nearest gets the credit.
            let by = area.map_or(by, |area| {
                events::nearest(presence, area.get("centre").to(), 0.0, said.team).to_variant()
            });
            obj.emit_signal("completed", &[team, by])
        }
        "started" => obj.emit_signal("started", &[team, by]),
        "interrupted" => {
            let reason = StringName::from(said.reason).to_variant();
            obj.emit_signal("interrupted", &[team, reason])
        }
        "blocked" => obj.emit_signal("blocked", &[by, team]),
        "progressed" => obj.emit_signal("progressed", &[said.value.to_variant(), team]),
        // The manager says these itself, on `completed`.
        "round_met" | "all_captured" => return,
        what => {
            let data = data(obj, said, captured).to_variant();
            obj.emit_signal("event", &[StringName::from(what).to_variant(), data])
        }
    };
}

/// Everything a step said, in order.
fn say_all(all: &AnyArray, said: &[Said], presence: &Gd<Object>) {
    let mut captured = false;
    for one in said {
        captured |= one.what == "captured";
        if let Some(mut obj) = all
            .get(one.objective)
            .and_then(|o| o.try_to::<Gd<Object>>().ok())
        {
            say(&mut obj, one, presence, captured);
        }
    }
}

/// A flag's capture, asked of a script with its own.
fn script_capture(flag: &mut Gd<Object>, turn: &Turn) {
    if int(flag, "state") != CARRIED {
        return;
    }
    let flags = turn.set.clone().call("flags", &[]);
    let team = flag.call("progressing_team", &[]);
    let target = flag.call("capture_area_for", &[team, flags.clone()]);
    let Ok(mut target) = target.try_to::<Gd<Object>>() else {
        return;
    };
    let carrier = flag.get("carrier");
    let at = turn
        .presence
        .clone()
        .call("position_of", std::slice::from_ref(&carrier));
    if !target.call("contains", &[at]).booleanize() {
        return;
    }
    let may = flag.call("may_capture", &[flags]);
    if may.try_to::<Gd<Object>>().is_ok_and(|may| yes(&may, "ok")) {
        flag.call("capture", &[carrier]);
    }
}

/// A step a game's script overrides: 0 touch, 1 tick, 2 capture.
fn script_step(obj: &Variant, phase: usize, turn: &Turn) {
    let Ok(mut obj) = obj.try_to::<Gd<Object>>() else {
        return;
    };
    if phase == 1 {
        let presence = turn.presence.to_variant();
        obj.call(
            "advance",
            &[turn.tick.to_variant(), presence, turn.rules.to_variant()],
        );
        return;
    }
    if own::kind(&obj) != own::FLAG {
        return;
    }
    if phase == 0 {
        if let Some(flags) = set_flags(&turn.set) {
            own::offer(obj, turn.presence.clone(), &flags);
        }
    } else {
        script_capture(&mut obj, turn);
    }
}

impl GSSimObjectiveTick {
    /// Reads `set` again when it is another or was rebuilt. The revision it has.
    fn attach(&self, set: &Gd<Object>) -> i64 {
        let revision = int(set, "revision");
        {
            let a = self.attached.borrow();
            if a.set == id(set) && a.revision == revision {
                return revision;
            }
        }
        let all = list(set, "objectives");
        let own = all
            .iter_shared()
            .map(|o| o.try_to::<Gd<Object>>().map_or(0, |o| own::own(&o)) as u8)
            .collect();
        let mut sim = GSSimObjectives::new_gd();
        let read = sim.bind_mut().define(all);
        self.attached.replace(Attached {
            set: id(set),
            revision,
            sim: read.then_some(sim),
            own,
            stock: is_stock(set, "gs_objective_set.gd"),
        });
        revision
    }

    fn presence_own(&self, presence: &Gd<Object>) -> bool {
        let (seen, own) = self.presence.get();
        if seen == id(presence) {
            return own;
        }
        let own = !is_stock(presence, "gs_objective_presence.gd");
        self.presence.set((id(presence), own));
        own
    }

    /// Flag touches where `touches`, then every objective from `first` on, then flag captures.
    fn run(&self, turn: &Turn, touches: bool, first: usize) {
        let revision = self.attach(&turn.set);
        let (sim, own, stock) = {
            let a = self.attached.borrow();
            (a.sim.clone(), a.own.clone(), a.stock)
        };
        let all = list(&turn.set, "objectives");
        let count = all.len();
        let Some(mut sim) = sim.filter(|_| count > 0) else {
            return;
        };
        // A set with a script of its own may answer owns_all itself, so its gates are asked.
        let made = if stock {
            list(&turn.set, "_gates")
        } else {
            VarArray::new().upcast_any_array()
        };
        let presence_own = self.presence_own(&turn.presence);
        let mut step = if touches { 0 } else { count + first };
        while step < count * 3 {
            let next = GSSimObjectives::run_tick(
                sim.clone(),
                all.clone(),
                turn.presence.clone(),
                presence_own,
                turn.rules.clone(),
                own.clone(),
                made.clone(),
                step as i64,
                turn.tick,
            );
            if next == super::FAILED {
                own::unread(count);
                return;
            }
            if next < 0 {
                step = place(-2 - next);
                script_step(&all.at(step % count), step / count, turn);
                step += 1;
            } else {
                let said = sim.bind_mut().said();
                say_all(&all, &said, &turn.presence);
                step = place(next);
            }
            if int(&turn.set, "revision") != revision {
                return; // A handler rebuilt the set.
            }
        }
    }

    /// Whether `flag_step_fn` may move this set: flags alone, with nothing overridden and no gate of the game's own.
    fn steps_flags(&self, turn: &Turn) -> bool {
        let now = (
            id(&turn.set),
            int(&turn.set, "revision"),
            id(&turn.presence),
            id(&turn.rules),
        );
        let (asked, answer) = self.flags.get();
        if asked == now {
            return answer;
        }
        let all = list(&turn.set, "objectives");
        let plain = |obj: Variant| {
            let Ok(obj) = obj.try_to::<Gd<Object>>() else {
                return false;
            };
            object(&obj, "def").is_some_and(|d| int(&d, "kind") == FLAG && !yes(&d, "wins_round"))
                && own::own(&obj) == 0
        };
        own::complain_rules(&turn.rules);
        let answer = !all.is_empty()
            && !self.presence_own(&turn.presence)
            && is_stock(&turn.set, "gs_objective_set.gd")
            && events::gates(&turn.set)
            && all.iter_shared().all(plain);
        self.flags.set((now, answer));
        answer
    }

    /// A tick of flags alone through the presence's `flag_step_fn`, touches and captures looked for. `None`: nothing was
    /// done. Else how many flags have had it, and whether the rest of the tick, captures included, is still to run.
    fn step_flags(&self, turn: &Turn) -> Option<(usize, bool)> {
        let step = turn
            .presence
            .get("flag_step_fn")
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid)?;
        if !self.steps_flags(turn) {
            return None;
        }
        let all = list(&turn.set, "objectives");
        let revision = int(&turn.set, "revision");
        let mut next = 0_i64;
        loop {
            let got = whole(step.callv(&varray![&all.to_variant(), next, turn.tick]));
            if got < 0 {
                return (next > 0).then(|| (place(next), true));
            }
            next = got & 0xFFFF;
            if got & PROGRESSED == 0 {
                return Some((place(next), false));
            }
            if let Some(mut flag) = all
                .get(place(next - 1))
                .and_then(|f| f.try_to::<Gd<Object>>().ok())
            {
                let (fraction, team) = (flag.get("_last_fraction"), flag.get("_carrier_team"));
                flag.emit_signal("progressed", &[fraction, team]);
            }
            if int(&turn.set, "revision") != revision {
                return Some((list(&turn.set, "objectives").len(), true)); // A handler rebuilt the set.
            }
        }
    }

    /// A sweep is announced once, until the team no longer holds everything.
    fn forget_sweep(manager: &mut Gd<Object>, set: &Gd<Object>) {
        let team = int(manager, "_announced_sweep");
        if team == 0 {
            return;
        }
        let holds = if is_stock(set, "gs_objective_set.gd") {
            owns_everything(set, team)
        } else {
            set.clone()
                .call("owns_everything", &[team.to_variant()])
                .booleanize()
        };
        if !holds {
            manager.set("_announced_sweep", &0.to_variant());
        }
    }

    /// `manager.advance`, by the game's own where its class has one.
    fn advance_any(&self, manager: &mut Gd<Object>, tick: i64, touches: bool) {
        if MANAGER.own(manager) & ADVANCE != 0 {
            manager.call("advance", &[tick.to_variant(), touches.to_variant()]);
        } else {
            self.tick_manager(manager, tick, touches);
        }
    }

    fn tick_manager(&self, manager: &mut Gd<Object>, tick: i64, touches: bool) {
        manager.set("_tick", &tick.to_variant());
        if let Some(turn) = turn(manager, tick) {
            self.run(&turn, touches, 0);
            Self::forget_sweep(manager, &turn.set);
        }
    }

    fn tick_flags(&self, manager: &mut Gd<Object>, tick: i64) -> bool {
        let Some(turn) = turn(manager, tick) else {
            return false;
        };
        let Some((done, left)) = self.step_flags(&turn) else {
            return false;
        };
        manager.set("_tick", &tick.to_variant());
        if left {
            self.run(&turn, false, done);
        }
        Self::forget_sweep(manager, &turn.set);
        true
    }

    fn tick_ctf(&self, ctf: &mut Gd<Object>, tick: i64, live: bool) {
        let Some(mut manager) = object(ctf, "manager") else {
            return;
        };
        if !yes(ctf, "authoritative") || yes(ctf, "finished") {
            return;
        }
        set_live(&mut manager, live);
        if !live {
            self.advance_any(&mut manager, tick, false);
            return;
        }
        let ticks = int(ctf, "live_ticks") + 1;
        ctf.set("live_ticks", &ticks.to_variant());
        let done = if MANAGER.own(&manager) & FLAGS != 0 {
            manager
                .call("advance_flags", &[tick.to_variant()])
                .booleanize()
        } else {
            self.tick_flags(&mut manager, tick)
        };
        if !done {
            // Takes or returns every flag a living player stands on; a carrier takes no second flag.
            self.advance_any(&mut manager, tick, true);
        }
        let limit = object(ctf, "rules").map_or(0, |r| int(&r, "time_limit_sec"));
        // Read again: a handler of this tick may have reset the match.
        if limit > 0 && int(ctf, "live_ticks") >= limit * int(ctf, "tick_rate") {
            let leader = events::leader(ctf);
            events::finish(ctf, leader, StringName::from("time_limit"));
        }
    }
}

pub(crate) fn drop_flag(flag: &mut Gd<Object>, at: Vector3) {
    static FLAG: Stock = Stock::new("gs_objective_flag.gd", &["drop"]);
    if !FLAG.extends(flag) || FLAG.own(flag) != 0 {
        flag.call("drop", &vslice![at]);
        return;
    }
    if int(flag, "state") != CARRIED {
        return;
    }
    let Some(def) = object(flag, "def") else {
        return;
    };
    let was = flag.get("carrier");
    let team = flag.get("_carrier_team");
    let left = def.get("flag_return_ticks");
    flag.set("state", &2i64.to_variant());
    flag.set("carrier", &GString::new().to_variant());
    flag.set("_carrier_team", &0i64.to_variant());
    flag.set("at", &at.to_variant());
    flag.set("return_left", &left);
    flag.set("dropper", &was);
    flag.set("pickup_delay_left", &def.get("flag_pickup_delay_ticks"));
    flag.set("phase", &1i64.to_variant());
    flag.set("_last_fraction", &(-1.0f64).to_variant());
    flag.emit_signal("interrupted", &vslice![team, StringName::from("dropped")]);
    let data = vdict! {"by" => &was, "at" => at, "returns_in" => &left};
    flag.emit_signal("event", &vslice![StringName::from("dropped"), data]);
}

pub(crate) fn return_flag(flag: &mut Gd<Object>, by: GString) {
    static FLAG: Stock = Stock::new("gs_objective_flag.gd", &["send_home", "_send_home"]);
    if !FLAG.extends(flag) || FLAG.own(flag) != 0 {
        flag.call("send_home", &vslice![by]);
        return;
    }
    if int(flag, "state") == 0 {
        return;
    }
    let was = flag.get("carrier");
    flag.set("state", &0i64.to_variant());
    flag.set("carrier", &GString::new().to_variant());
    flag.set("_carrier_team", &0i64.to_variant());
    let home = flag.get("_home");
    flag.set("at", &home);
    flag.set("return_left", &0i64.to_variant());
    flag.set("dropper", &GString::new().to_variant());
    flag.set("pickup_delay_left", &0i64.to_variant());
    flag.set("phase", &1i64.to_variant());
    let data = vdict! {"by" => &by, "from" => &was};
    flag.emit_signal("event", &vslice![StringName::from("returned"), data]);
}

fn set_live(manager: &mut Gd<Object>, live: bool) {
    if MANAGER.own(manager) & LIVE != 0 {
        manager.call("set_live", &[live.to_variant()]);
    } else if let Some(mut rules) = object(manager, "rules") {
        rules.set("live", &live.to_variant());
    }
}

fn driver(manager: &Gd<Object>) -> Option<Gd<GSSimObjectiveTick>> {
    manager.get("_native").try_to().ok()
}

/// `ctf.advance(tick, live)` for a native host. An override, or a gs-objective older than this class, is called.
pub(crate) fn drive_ctf(ctf: &mut Gd<Object>, tick: i64, live: bool) {
    let driver = object(ctf, "manager").and_then(|m| driver(&m));
    match driver.filter(|_| CTF.own(ctf) == 0) {
        Some(driver) => driver.bind().tick_ctf(ctf, tick, live),
        None => {
            ctf.call("advance", &[tick.to_variant(), live.to_variant()]);
        }
    }
}

/// `manager.set_live(live)` where there is a match to say so, then `manager.advance(tick)`, as [`drive_ctf`].
pub(crate) fn drive_manager(manager: &mut Gd<Object>, tick: i64, live: Option<bool>) {
    if let Some(live) = live {
        set_live(manager, live);
    }
    match driver(manager) {
        Some(driver) => driver.bind().advance_any(manager, tick, false),
        None => {
            manager.call("advance", &[tick.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimObjectiveTick {
    /// `GSObjectiveManager.advance`: the only thing that moves anything there. `touches` has living players take and
    /// return the flags they stand on, as capture the flag does.
    #[func]
    fn advance(&self, mut manager: Gd<Object>, tick: i64, touches: bool) {
        crate::calls::hit("GSSimObjectiveTick.advance");
        self.tick_manager(&mut manager, tick, touches);
    }

    /// `GSObjectiveManager.advance_flags`: a capture-the-flag tick through `GSObjectivePresence.flag_step_fn`, which looks
    /// for touches as well. False, with nothing done, when there is no such callable or somebody touches, drops, returns
    /// or scores a flag: [method advance] with touches then does it.
    #[func]
    fn advance_flags(&self, mut manager: Gd<Object>, tick: i64) -> bool {
        crate::calls::hit("GSSimObjectiveTick.advance_flags");
        self.tick_flags(&mut manager, tick)
    }

    /// `GSObjectiveCtf.advance`: one tick of the match, played while `live`.
    #[func]
    fn advance_ctf(&self, mut ctf: Gd<Object>, tick: i64, live: bool) {
        crate::calls::hit("GSSimObjectiveTick.advance_ctf");
        self.tick_ctf(&mut ctf, tick, live);
    }

    /// One objective's own tick, for a caller of `GSObjective.advance` and an override that calls `super`.
    #[func]
    fn run_alone(objective: Gd<Object>, presence: Gd<Object>, rules: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimObjectiveTick.run_alone");
        let sim = GSSimObjectives::new_gd();
        if let Some((all, said)) = own::alone(&sim, &objective, &presence, rules, tick) {
            say_all(&all, &said, &presence);
        }
    }
}
