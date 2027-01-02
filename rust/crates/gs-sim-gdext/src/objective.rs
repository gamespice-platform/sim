//! [`GSSimObjectives`]: `gs-objective`'s manager and six kinds, run natively (`gs_sim_objective`).
//!
//! Definitions and rules are read off the script resources by property name, so nothing here needs that addon. A
//! participant is named by the script's own `String` key, "" being nobody. A host whose game overrides a kind, the
//! manager or the presence keeps the script; this class cannot see such a thing.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_objective::{Area, Def, Event, Kind, People, Person, Rules, Set, Shape, State, Touch};

/// Bumped when a method's meaning or arguments change.
/// 2: `begin`, `ready`, `set_rows`, `absent`, `add_person`, `run_from`.
const API: i64 = 2;
/// Values per person in `set_people`: team, value, may capture, may block.
const PERSON: usize = 4;

pub(crate) fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn out3(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// One property, or the name of what was wrong with it.
fn read<T: FromGodot>(from: &Gd<Object>, name: &str, wrong: &mut Vec<String>) -> Option<T> {
    let v = from.get(name);
    let got = (!v.is_nil())
        .then(|| v.try_to_relaxed::<T>().ok())
        .flatten();
    if got.is_none() {
        wrong.push(format!("{name} is {:?}", v.get_type()));
    }
    got
}

macro_rules! fields {
    ($from:expr, $into:expr, $wrong:expr, $($name:ident: $ty:ty),* $(,)?) => {
        $(if let Some(v) = read::<$ty>($from, stringify!($name), $wrong) {
            $into.$name = v;
        })*
    };
}

fn area(from: &Gd<Object>, name: &str, wrong: &mut Vec<String>) -> Option<Area> {
    let a = from
        .get(name)
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()?;
    let shape = match read::<i64>(&a, "shape", wrong)? {
        0 => Shape::Sphere,
        1 => Shape::Cylinder,
        2 => Shape::Box,
        _ => Shape::Everywhere,
    };
    Some(Area {
        shape,
        centre: vec3(read(&a, "centre", wrong)?),
        radius: read(&a, "radius", wrong)?,
        half_height: read(&a, "half_height", wrong)?,
        half_extents: vec3(read(&a, "half_extents", wrong)?),
    })
}

fn texts(from: &Gd<Object>, name: &str, wrong: &mut Vec<String>) -> Vec<String> {
    read::<AnyArray>(from, name, wrong)
        .map(|a| a.iter_shared().map(|v| v.to_string()).collect())
        .unwrap_or_default()
}

/// One `GSObjectiveDef`; the ids it names are resolved against `ids`.
pub(crate) fn definition(from: &Gd<Object>, ids: &[String], wrong: &mut Vec<String>) -> Def {
    let w = wrong;
    let mut d = Def::default();
    let place = |id: &str| ids.iter().position(|n| n == id);
    d.kind = match read::<i64>(from, "kind", w) {
        Some(1) => Kind::Bomb,
        Some(2) => Kind::Payload,
        Some(3) => Kind::Flag,
        Some(4) => Kind::Rescue,
        Some(5) => Kind::Holdout,
        _ => Kind::Capture,
    };
    d.area = area(from, "area", w);
    d.flag_capture_area = area(from, "flag_capture_area", w);
    d.rescue_area = area(from, "rescue_area", w);
    fields!(from, d, w,
        initial_team: i64, wins_round: bool, capture_ticks: i64, capture_required_to_start: i64,
        capture_required: i64, capture_scales_with_players: bool, bomb_plant_ticks: i64, bomb_fuse_ticks: i64,
        bomb_defuse_ticks: i64, bomb_defuse_kit_ticks: i64, bomb_defuse_radius: f64, bomb_pickup_radius: f64,
        payload_speed: f64, payload_push_radius: f64, payload_recede_ticks: i64, flag_return_ticks: i64,
        flag_touch_returns: bool, flag_requires_own_at_home: bool, flag_touch_radius: f64,
        flag_capture_at_own_stand: bool, flag_pickup_delay_ticks: i64, rescue_touch_radius: f64,
        rescue_follow_distance: f64, rescue_required: i64, holdout_ticks: i64, holdout_requires_presence: bool,
        holdout_all_teams: bool,
    );
    if let Some(v) = read::<PackedInt32Array>(from, "capturable_by", w) {
        d.capturable_by = v.as_slice().iter().map(|&t| i64::from(t)).collect();
    }
    if let Some(v) = read::<PackedVector3Array>(from, "payload_path", w) {
        d.payload_path = v.as_slice().iter().map(|&p| vec3(p)).collect();
    }
    if let Some(v) = read::<PackedInt32Array>(from, "payload_gradient", w) {
        d.payload_gradient = v.as_slice().iter().map(|&g| i64::from(g)).collect();
    }
    if let Some(v) = read::<PackedFloat32Array>(from, "payload_checkpoints", w) {
        d.payload_checkpoints = v.as_slice().iter().map(|&c| f64::from(c)).collect();
    }
    if let Some(v) = read::<PackedVector3Array>(from, "rescue_starts", w) {
        d.rescue_starts = v.as_slice().iter().map(|&p| vec3(p)).collect();
    }
    d.rescue_followers = texts(from, "rescue_followers", w).len();
    if let Some(needs) = read::<AnyDictionary>(from, "requires_owned", w) {
        for (team, list) in needs.iter_shared() {
            let Ok(team) = team.try_to::<i64>() else {
                w.push("requires_owned has a key that is no team".into());
                continue;
            };
            let places = list
                .try_to::<AnyArray>()
                .map(|a| a.iter_shared().map(|id| place(&id.to_string())).collect())
                .unwrap_or_else(|_| {
                    // A packed list of ids.
                    list.try_to::<PackedStringArray>()
                        .map(|a| {
                            a.as_slice()
                                .iter()
                                .map(|id| place(&id.to_string()))
                                .collect()
                        })
                        .unwrap_or_default()
                });
            d.requires_owned.push((team, places));
        }
    }
    let owner_of = read::<StringName>(from, "holdout_owner_of", w)
        .map(|s| s.to_string())
        .unwrap_or_default();
    d.holdout_has_owner_of = !owner_of.is_empty();
    d.holdout_owner = place(&owner_of);
    d
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimObjectives {
    pub(crate) set: Set,
    ids: Vec<String>,
    /// Each objective's follower ids, for a rescue's wire and events.
    pub(crate) followers: Vec<Vec<String>>,
    /// The keys seen, a key's number being its place.
    keys: Vec<String>,
    numbers: std::collections::HashMap<String, i64>,
    pub(crate) people: Vec<Person>,
    pub(crate) events: Vec<Event>,
    pub(crate) live: crate::objective_live::Live,
}

impl GSSimObjectives {
    pub(crate) fn number(&mut self, key: &str) -> i64 {
        if let Some(&n) = self.numbers.get(key) {
            return n;
        }
        let n = self.keys.len() as i64;
        self.keys.push(key.to_owned());
        self.numbers.insert(key.to_owned(), n);
        n
    }

    pub(crate) fn who(&mut self, key: &GString) -> Option<i64> {
        let key = key.to_string();
        (!key.is_empty()).then(|| self.number(&key))
    }

    pub(crate) fn key(&self, who: Option<i64>) -> GString {
        who.and_then(|n| usize::try_from(n).ok())
            .and_then(|n| self.keys.get(n))
            .map_or_else(GString::new, |k| GString::from(k.as_str()))
    }

    fn follower(&self, objective: i64, id: &GString) -> Option<(usize, usize)> {
        let i = usize::try_from(objective).ok()?;
        let id = id.to_string();
        let f = self.followers.get(i)?.iter().position(|f| *f == id)?;
        Some((i, f))
    }
}

pub(crate) fn place(i: i64) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

/// An event with its keys as the script knows them.
pub(crate) struct Said {
    pub(crate) objective: usize,
    pub(crate) what: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) team: i64,
    pub(crate) by: GString,
    pub(crate) value: f64,
    pub(crate) at: Vector3,
    pub(crate) follower: GString,
}

impl Said {
    pub(crate) fn dictionary(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        d.set("objective", self.objective as i64);
        d.set("what", &StringName::from(self.what));
        d.set("reason", &GString::from(self.reason));
        d.set("team", self.team);
        d.set("by", &self.by);
        d.set("value", self.value);
        d.set("at", self.at);
        d.set("follower", &self.follower);
        d
    }
}

impl GSSimObjectives {
    /// What has been said since the last call, in the order the script's signals fire.
    pub(crate) fn said(&mut self) -> Vec<Said> {
        let events = std::mem::take(&mut self.events);
        let said = events.iter().map(|e| Said {
            objective: e.objective,
            what: e.what,
            reason: e.reason,
            team: e.team,
            by: self.key(e.by),
            value: e.value,
            at: out3(e.at),
            follower: e
                .follower
                .and_then(|f| self.followers.get(e.objective)?.get(f))
                .map_or_else(GString::new, |f| GString::from(f.as_str())),
        });
        said.collect()
    }

    pub(crate) fn run(&mut self, tick: i64) {
        self.set
            .advance(tick, People(&self.people), &mut self.events);
    }
}

#[godot_api]
impl GSSimObjectives {
    #[func]
    fn api_level() -> i64 {
        crate::calls::hit("GSSimObjectives.api_level");
        API
    }

    /// The set's `GSObjectiveDef`s in order, already validated by the script. Everything starts over. False (and an
    /// empty set) when one could not be read.
    #[func]
    pub(crate) fn set_defs(&mut self, defs: AnyArray) -> bool {
        crate::calls::hit("GSSimObjectives.set_defs");
        let objects: Vec<Option<Gd<Object>>> = defs
            .iter_shared()
            .map(|v| v.try_to::<Gd<Object>>().ok())
            .collect();
        let mut wrong = Vec::new();
        self.ids = objects
            .iter()
            .map(|o| {
                o.as_ref()
                    .map_or_else(String::new, |o| o.get("id").to_string())
            })
            .collect();
        let mut read_defs = Vec::with_capacity(objects.len());
        self.followers.clear();
        for o in &objects {
            let Some(o) = o else {
                wrong.push("a def is not an object".to_string());
                continue;
            };
            read_defs.push(definition(o, &self.ids, &mut wrong));
            self.followers
                .push(texts(o, "rescue_followers", &mut wrong));
        }
        self.events.clear();
        if !wrong.is_empty() {
            godot_error!("GSSimObjectives: {}", wrong.join(", "));
            read_defs.clear();
            self.ids.clear();
            self.followers.clear();
        }
        let ok = wrong.is_empty();
        self.set = Set::new(self.set.rules, read_defs);
        self.live = Default::default();
        ok
    }

    /// A `GSObjectiveRules`, or anything with its properties. `live` and `overtime` are read from it too, so send it
    /// again (or use [method set_live]) when they change.
    #[func]
    pub(crate) fn set_rules(&mut self, rules: Gd<Object>) -> bool {
        crate::calls::hit("GSSimObjectives.set_rules");
        let mut wrong = Vec::new();
        let mut r = Rules::default();
        fields!(&rules, r, &mut wrong,
            block_style: i64, deteriorate_ticks: i64, overtime_decay_multiplier: f64, block_credit_fraction: f64,
            capture_recovery_ticks: i64, payload_speed_one: f64, payload_speed_two: f64, payload_speed_three: f64,
            payload_recede_speed: f64, payload_recede_overtime_ticks: i64, payload_defenders_block: bool,
            live: bool, overtime: bool,
        );
        if !wrong.is_empty() {
            godot_error!("GSSimObjectives: rules: {}", wrong.join(", "));
            return false;
        }
        self.set.rules = r;
        true
    }

    #[func]
    fn set_live(&mut self, live: bool, overtime: bool) {
        crate::calls::hit("GSSimObjectives.set_live");
        self.set.rules.live = live;
        self.set.rules.overtime = overtime;
    }

    /// The living, in participant order, for every call until the next one: keys, positions, and four values each
    /// (team, capture value, may capture, may block). A key that is not here counts as dead.
    #[func]
    fn set_people(
        &mut self,
        keys: PackedStringArray,
        at: PackedVector3Array,
        rows: PackedInt64Array,
    ) -> bool {
        crate::calls::hit("GSSimObjectives.set_people");
        self.people.clear();
        let (rows, rest) = rows.as_slice().as_chunks::<PERSON>();
        if at.len() != keys.len() || rows.len() != keys.len() || !rest.is_empty() {
            godot_error!("GSSimObjectives: set_people's arrays do not match");
            return false;
        }
        for ((key, &p), row) in keys.as_slice().iter().zip(at.as_slice()).zip(rows) {
            let key = self.number(&key.to_string());
            self.people.push(Person {
                key,
                at: vec3(p),
                team: row[0],
                value: row[1].max(0),
                may_capture: row[2] != 0,
                may_block: row[3] != 0,
            });
        }
        true
    }

    /// The whole manager's tick. What it said waits for [method take_events].
    #[func]
    fn advance(&mut self, tick: i64) {
        crate::calls::hit("GSSimObjectives.advance");
        self.run(tick);
    }

    /// One objective's tick, for a host that acts on events between objectives; then [method finish_advance].
    #[func]
    fn advance_one(&mut self, objective: i64, tick: i64) {
        crate::calls::hit("GSSimObjectives.advance_one");
        self.set.advance_one(
            place(objective),
            tick,
            People(&self.people),
            &mut self.events,
        );
    }

    #[func]
    fn finish_advance(&mut self) {
        crate::calls::hit("GSSimObjectives.finish_advance");
        self.set
            .finish_advance(People(&self.people), &mut self.events);
    }

    /// What has been said since the last call, in the order the script's signals fire: `objective` (place), `what`,
    /// `reason`, `team`, `by` (key), `value`, `at`, `follower` (id).
    #[func]
    fn take_events(&mut self) -> VarArray {
        crate::calls::hit("GSSimObjectives.take_events");
        let said = self.said();
        said.iter().map(|e| e.dictionary().to_variant()).collect()
    }

    /// One objective as the script's `to_wire` writes it, for `apply_wire`. Empty for a place there is not.
    #[func]
    fn wire(&mut self, objective: i64) -> VarDictionary {
        crate::calls::hit("GSSimObjectives.wire");
        let mut d = VarDictionary::new();
        let i = place(objective);
        let Some(o) = self.set.objectives.get_mut(i) else {
            return d;
        };
        let (f, t) = (o.progress(), o.progressing_team());
        let o = self.set.objectives[i].clone();
        d.set("id", &GString::from(self.ids[i].as_str()));
        d.set("k", o.def.kind as i64);
        d.set("p", o.base.phase as i64);
        d.set("o", o.base.owner);
        d.set("f", f);
        d.set("t", t);
        d.set("l", o.base.locked);
        match &o.state {
            State::Capture(k) => {
                d.set("c", k.capturing_team);
                d.set("b", k.blocked);
                d.set("r", k.remaining);
                d.set("tt", k.total);
            }
            State::Bomb(k) => {
                d.set("s", k.state as i64);
                d.set("c", &self.key(k.carrier));
                d.set("at", out3(k.at));
                d.set("fu", k.fuse_left);
                d.set("ac", &self.key(k.actor));
                d.set("ap", k.actor_ticks);
                d.set("at2", k.actor_total);
            }
            State::Flag(k) => {
                d.set("s", k.state as i64);
                d.set("c", &self.key(k.carrier));
                d.set("at", out3(k.at));
                d.set("rl", k.return_left);
                d.set("ct", k.carrier_team);
                d.set("n", k.captures);
                d.set("dp", &self.key(k.dropper));
                d.set("pd", k.pickup_delay_left);
            }
            State::Holdout(k) => {
                let mut clocks = VarDictionary::new();
                for &(team, left) in &k.clocks {
                    clocks.set(&GString::from(team.to_string().as_str()), left);
                }
                d.set("cl", &clocks);
            }
            State::Payload(k) => {
                d.set("d", k.distance);
                d.set("fd", k.floor_distance);
                d.set("sl", k.speed_level);
                d.set("pu", k.pushers);
                d.set("rc", k.receding);
            }
            State::Rescue(k) => {
                let mut followers = VarDictionary::new();
                for (id, f) in self.followers[i].iter().zip(&k.followers) {
                    let mut entry = VarArray::new();
                    entry.push(&(f.state as i64).to_variant());
                    entry.push(&out3(f.at).to_variant());
                    entry.push(&self.key(f.leader).to_variant());
                    followers.set(&GString::from(id.as_str()), &entry);
                }
                d.set("fw", &followers);
                d.set("rn", k.rescued);
            }
        }
        d
    }

    /// A flag touched by `key`: 0 nothing, 1 returned, 2 taken.
    #[func]
    fn touch(&mut self, objective: i64, key: GString) -> i64 {
        crate::calls::hit("GSSimObjectives.touch");
        let Some(key) = self.who(&key) else {
            return 0;
        };
        match self.set.touch(
            place(objective),
            key,
            People(&self.people),
            &mut self.events,
        ) {
            Touch::Refused => 0,
            Touch::Returned => 1,
            Touch::Taken => 2,
        }
    }

    /// A flag or a bomb let go at `at`.
    #[func]
    fn drop_at(&mut self, objective: i64, at: Vector3) -> bool {
        crate::calls::hit("GSSimObjectives.drop_at");
        self.set
            .drop_at(place(objective), vec3(at), &mut self.events)
    }

    #[func]
    fn send_home(&mut self, objective: i64, by: GString) -> bool {
        crate::calls::hit("GSSimObjectives.send_home");
        let by = self.who(&by);
        self.set.send_home(place(objective), by, &mut self.events)
    }

    #[func]
    fn capture(&mut self, objective: i64, by: GString) -> bool {
        crate::calls::hit("GSSimObjectives.capture");
        let by = self.who(&by);
        self.set.capture(place(objective), by, &mut self.events)
    }

    #[func]
    fn give_to(&mut self, objective: i64, key: GString) -> bool {
        crate::calls::hit("GSSimObjectives.give_to");
        let Some(key) = self.who(&key) else {
            return false;
        };
        self.set.give_to(place(objective), key, &mut self.events)
    }

    #[func]
    fn try_pick_up(&mut self, objective: i64, key: GString) -> bool {
        crate::calls::hit("GSSimObjectives.try_pick_up");
        let Some(key) = self.who(&key) else {
            return false;
        };
        self.set.try_pick_up(
            place(objective),
            key,
            People(&self.people),
            &mut self.events,
        )
    }

    #[func]
    fn begin_plant(&mut self, objective: i64, key: GString) -> bool {
        crate::calls::hit("GSSimObjectives.begin_plant");
        let Some(key) = self.who(&key) else {
            return false;
        };
        self.set.begin_plant(
            place(objective),
            key,
            People(&self.people),
            &mut self.events,
        )
    }

    #[func]
    fn cancel_plant(&mut self, objective: i64) {
        crate::calls::hit("GSSimObjectives.cancel_plant");
        self.set.cancel_plant(place(objective), &mut self.events);
    }

    #[func]
    fn begin_defuse(&mut self, objective: i64, key: GString, with_kit: bool) -> bool {
        crate::calls::hit("GSSimObjectives.begin_defuse");
        let Some(key) = self.who(&key) else {
            return false;
        };
        self.set.begin_defuse(
            place(objective),
            key,
            People(&self.people),
            with_kit,
            &mut self.events,
        )
    }

    #[func]
    fn cancel_defuse(&mut self, objective: i64) {
        crate::calls::hit("GSSimObjectives.cancel_defuse");
        self.set.cancel_defuse(place(objective), &mut self.events);
    }

    #[func]
    fn take_follower(&mut self, objective: i64, follower: GString, key: GString) -> bool {
        crate::calls::hit("GSSimObjectives.take_follower");
        let (Some((i, f)), Some(key)) = (self.follower(objective, &follower), self.who(&key))
        else {
            return false;
        };
        self.set
            .take(i, f, key, People(&self.people), &mut self.events)
    }

    #[func]
    fn release_follower(&mut self, objective: i64, follower: GString) -> bool {
        crate::calls::hit("GSSimObjectives.release_follower");
        let Some((i, f)) = self.follower(objective, &follower) else {
            return false;
        };
        self.set.release(i, f, &mut self.events)
    }

    #[func]
    fn lose_follower(&mut self, objective: i64, follower: GString, by: GString) -> bool {
        crate::calls::hit("GSSimObjectives.lose_follower");
        let by = self.who(&by);
        let Some((i, f)) = self.follower(objective, &follower) else {
            return false;
        };
        self.set.lose(i, f, by, &mut self.events)
    }

    /// The manager's `reset_round`: everything back, locked outside the round.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimObjectives.reset");
        self.set.reset();
    }

    /// The set's `set_round`: the places in play (empty = all) and `owners` as place/team pairs. False for a place
    /// there is not.
    #[func]
    fn set_round(&mut self, places: PackedInt64Array, owners: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimObjectives.set_round");
        let places: Vec<usize> = places.as_slice().iter().map(|&p| place(p)).collect();
        let (pairs, _) = owners.as_slice().as_chunks::<2>();
        let owners: Vec<(usize, i64)> = pairs.iter().map(|p| (place(p[0]), p[1])).collect();
        self.set.set_round(&places, &owners)
    }

    #[func]
    fn owns_everything(&self, team: i64) -> bool {
        crate::calls::hit("GSSimObjectives.owns_everything");
        self.set.owns_everything(team)
    }
}
