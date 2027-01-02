//! `GSSimObjectives` over the script's own objects: `gs-objective`'s manager keeps its `GSObjective`s, and each tick
//! their fields are read, the rules run here, and only what changed is written back. A touch, a drop, a reset or a
//! wire applied by script between ticks needs no telling.

use crate::objective::{GSSimObjectives, out3, place, vec3};
use godot::prelude::*;

use crate::any_dict;
use gs_sim_math::Vec3;
use gs_sim_objective::{
    Field, Fields, Follower, FollowerState, People, Person, State, follower_state,
};

/// Values per person in `set_rows`: team, value, may capture, may block.
const ROW: usize = 4;

/// What a field held when it was read, to tell what the tick changed.
enum Was {
    Int(i64),
    Float(f64),
    Flag(bool),
    At(Vec3),
    Who(Option<i64>),
    Numbers(Vec<(i64, i64)>),
    Names(Vec<String>),
    Followers(Vec<Follower>),
}

/// One objective's script object and what was read from it.
#[derive(Default)]
struct Row {
    object: Option<Gd<Object>>,
    /// The script's names in field order, made once.
    names: Vec<StringName>,
    was: Vec<Was>,
}

#[derive(Default)]
pub(crate) struct Live {
    /// The tick looks for touches as well, so who stands at a flag is wanted too.
    pub(crate) touching: bool,
    rows: Vec<Row>,
    /// The keys of the last tick's living with their numbers: the same people are mostly in the same places.
    seen: Vec<(GString, i64)>,
    follower_names: Vec<Vec<StringName>>,
    ok: bool,
}

struct Reader<'a> {
    host: &'a mut GSSimObjectives,
    object: Gd<Object>,
    names: &'a mut Vec<StringName>,
    follower_names: &'a [StringName],
    was: Vec<Was>,
    wrong: Vec<String>,
}

impl Reader<'_> {
    fn get<T: FromGodot>(&mut self, name: &'static str) -> Option<T> {
        let i = self.was.len();
        if self.names.len() <= i {
            self.names.push(StringName::from(name));
        }
        let v = self.object.get(&self.names[i]);
        let got = v.try_to_relaxed::<T>().ok();
        if got.is_none() {
            self.wrong.push(format!("{name} is {:?}", v.get_type()));
        }
        got
    }
}

fn numbers(from: &VarDictionary, mut key: impl FnMut(&Variant) -> Option<i64>) -> Vec<(i64, i64)> {
    if from.is_empty() {
        return Vec::new();
    }
    from.iter_shared()
        .filter_map(|(k, v)| Some((key(&k)?, v.try_to::<i64>().ok()?)))
        .collect()
}

impl Reader<'_> {
    /// The script's dictionary `name`, typed or not; empty when it is none.
    fn dictionary(&mut self, name: &'static str) -> VarDictionary {
        let d = self.get::<AnyDictionary>(name);
        d.map(any_dict::read).unwrap_or_default()
    }
}

impl Fields for Reader<'_> {
    fn field(&mut self, name: &'static str, value: Field) {
        let was = match value {
            Field::Int(v) => {
                *v = self.get(name).unwrap_or(*v);
                Was::Int(*v)
            }
            Field::Float(v) => {
                *v = self.get(name).unwrap_or(*v);
                Was::Float(*v)
            }
            Field::Flag(v) => {
                *v = self.get(name).unwrap_or(*v);
                Was::Flag(*v)
            }
            Field::At(v) => {
                *v = self.get(name).map_or(*v, vec3);
                Was::At(*v)
            }
            Field::Who(v) => {
                let key: GString = self.get(name).unwrap_or_default();
                *v = self.host.who(&key);
                Was::Who(*v)
            }
            Field::Teams(v) => {
                let d = self.dictionary(name);
                *v = numbers(&d, |k| k.try_to::<i64>().ok());
                Was::Numbers(v.clone())
            }
            Field::Credits(v) => {
                let d = self.dictionary(name);
                *v = numbers(&d, |k| self.host.who(&k.stringify()));
                Was::Numbers(v.clone())
            }
            Field::Names(v) => {
                let d = self.dictionary(name);
                *v = d.keys_shared().map(|k| k.to_string()).collect();
                Was::Names(v.clone())
            }
            Field::Followers(v) => {
                let d = self.dictionary(name);
                v.clear();
                for id in self.follower_names {
                    let one = d.get(id).and_then(|f| f.try_to::<AnyDictionary>().ok());
                    let one = one.map(any_dict::read);
                    let read = one.and_then(|f| {
                        Some(Follower {
                            state: follower_state(f.get("state")?.try_to::<i64>().ok()?),
                            at: vec3(f.get("at")?.try_to::<Vector3>().ok()?),
                            leader: self.host.who(&f.get("leader")?.stringify()),
                        })
                    });
                    match read {
                        Some(f) => v.push(f),
                        None => self.wrong.push(format!("follower {id} is not as expected")),
                    }
                }
                Was::Followers(v.clone())
            }
        };
        self.was.push(was);
    }
}

struct Writer<'a> {
    host: &'a GSSimObjectives,
    row: &'a mut Row,
    follower_names: &'a [StringName],
    i: usize,
}

impl Writer<'_> {
    fn set(&mut self, i: usize, value: &Variant) {
        if let Some(object) = &mut self.row.object {
            object.set(&self.row.names[i], value);
        }
    }

    /// The script's dictionary behind field `i`, emptied and refilled in place, as something may hold it.
    fn refill(&self, i: usize, fill: impl FnOnce(&mut VarDictionary)) {
        if let Some(d) = self.dictionary(i) {
            any_dict::edit(d, |d| {
                d.clear();
                fill(d);
            });
        }
    }

    fn dictionary(&self, i: usize) -> Option<AnyDictionary> {
        let object = self.row.object.as_ref();
        object.and_then(|o| o.get(&self.row.names[i]).try_to().ok())
    }
}

impl Fields for Writer<'_> {
    fn field(&mut self, _name: &'static str, value: Field) {
        let i = self.i;
        self.i += 1;
        // Taken out, and put back as what the script holds now: one call may store a row more than once, and a value
        // that has returned to what was read must still be written.
        let Some(slot) = self.row.was.get_mut(i) else {
            return;
        };
        let was = std::mem::replace(slot, Was::Flag(false));
        let now = match (value, was) {
            (Field::Int(v), Was::Int(w)) if *v != w => {
                self.set(i, &v.to_variant());
                Was::Int(*v)
            }
            (Field::Float(v), Was::Float(w)) if *v != w => {
                self.set(i, &v.to_variant());
                Was::Float(*v)
            }
            (Field::Flag(v), Was::Flag(w)) if *v != w => {
                self.set(i, &v.to_variant());
                Was::Flag(*v)
            }
            (Field::At(v), Was::At(w)) if *v != w => {
                self.set(i, &out3(*v).to_variant());
                Was::At(*v)
            }
            (Field::Who(v), Was::Who(w)) if *v != w => {
                let key = self.host.key(*v);
                self.set(i, &key.to_variant());
                Was::Who(*v)
            }
            (Field::Teams(v), Was::Numbers(w)) if *v != w => {
                self.refill(i, |d| {
                    for &(team, n) in v.iter() {
                        d.set(team, n);
                    }
                });
                Was::Numbers(v.clone())
            }
            (Field::Credits(v), Was::Numbers(w)) if *v != w => {
                self.refill(i, |d| {
                    for &(who, n) in v.iter() {
                        d.set(&self.host.key(Some(who)), n);
                    }
                });
                Was::Numbers(v.clone())
            }
            (Field::Names(v), Was::Names(w)) if *v != w => {
                self.refill(i, |d| {
                    for name in v.iter() {
                        d.set(name.as_str(), true);
                    }
                });
                Was::Names(v.clone())
            }
            (Field::Followers(v), Was::Followers(w)) if *v != w => {
                if let Some(d) = self.dictionary(i) {
                    for ((id, now), was) in self.follower_names.iter().zip(v.iter()).zip(&w) {
                        let one = d.get(id).and_then(|f| f.try_to::<AnyDictionary>().ok());
                        if let Some(one) = one.filter(|_| now != was) {
                            any_dict::edit(one, |one| {
                                one.set("state", now.state as i64);
                                one.set("at", out3(now.at));
                                one.set("leader", &self.host.key(now.leader));
                            });
                        }
                    }
                }
                Was::Followers(v.clone())
            }
            (_, was) => was,
        };
        if let Some(slot) = self.row.was.get_mut(i) {
            *slot = now;
        }
    }
}

impl GSSimObjectives {
    fn load(&mut self, i: usize, object: Gd<Object>, wrong: &mut Vec<String>) {
        // Out of `self` while its fields are read, as reading numbers the keys met.
        let mut o = std::mem::take(&mut self.set.objectives[i]);
        let mut names = std::mem::take(&mut self.live.rows[i].names);
        let follower_names = std::mem::take(&mut self.live.follower_names[i]);
        let mut reader = Reader {
            object: object.clone(),
            names: &mut names,
            follower_names: &follower_names,
            was: Vec::with_capacity(16),
            wrong: Vec::new(),
            host: self,
        };
        o.fields(&mut reader);
        let was = std::mem::take(&mut reader.was);
        wrong.append(&mut reader.wrong);
        self.live.rows[i] = Row {
            object: Some(object),
            names,
            was,
        };
        self.live.follower_names[i] = follower_names;
        self.set.objectives[i] = o;
    }

    pub(crate) fn store(&mut self, i: usize) {
        let mut o = std::mem::take(&mut self.set.objectives[i]);
        let mut row = std::mem::take(&mut self.live.rows[i]);
        let follower_names = std::mem::take(&mut self.live.follower_names[i]);
        o.fields(&mut Writer {
            host: self,
            row: &mut row,
            follower_names: &follower_names,
            i: 0,
        });
        self.live.follower_names[i] = follower_names;
        self.live.rows[i] = row;
        self.set.objectives[i] = o;
    }

    /// Reads every script object. False (said once a call) when one could not be read: nothing may be written then.
    pub(crate) fn load_all(&mut self, objects: &AnyArray) -> bool {
        let mut wrong = Vec::new();
        let n = self.set.objectives.len();
        if objects.len() == n {
            self.live.rows.resize_with(n, Row::default);
            if self.live.follower_names.len() != n {
                self.live.follower_names = self
                    .followers
                    .iter()
                    .map(|ids| ids.iter().map(StringName::from).collect())
                    .collect();
            }
            for (i, object) in objects.iter_shared().enumerate() {
                match object.try_to::<Gd<Object>>() {
                    Ok(object) => self.load(i, object, &mut wrong),
                    Err(_) => wrong.push(format!("objective {i} is no object")),
                }
            }
        } else {
            wrong.push("the objects do not match the definitions".to_string());
        }
        self.live.ok = wrong.is_empty();
        if !self.live.ok {
            godot_error!("GSSimObjectives: begin: {}", wrong.join(", "));
        }
        self.live.ok
    }

    /// The tick may not run on what was read: [method GSSimObjectives.ready] says no.
    pub(crate) fn unread(&mut self) {
        self.live.ok = false;
    }

    /// The places of the people somebody's area holds or an objective follows.
    pub(crate) fn wanted(&self) -> PackedInt32Array {
        let rules = self.set.rules;
        let areas: Vec<_> = self
            .set
            .objectives
            .iter()
            .filter_map(|o| o.counted_area(&rules))
            .collect();
        let mut followed = Vec::new();
        let mut flags = Vec::new();
        for o in &self.set.objectives {
            o.followed(&mut followed);
            if let State::Flag(f) = &o.state
                && self.live.touching
            {
                flags.push((f.at, o.def.flag_touch_radius));
            }
        }
        let touches = |at: Vec3| {
            flags
                .iter()
                .any(|&(flag, reach)| f64::from(at.distance_to(flag)) <= reach)
        };
        self.people
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                followed.contains(&p.key) || areas.iter().any(|a| a.contains(p.at)) || touches(p.at)
            })
            .map(|(i, _)| i as i32)
            .collect()
    }

    /// The number of the living's `i`th key, by last tick's list where it still holds.
    fn seen(&mut self, i: usize, key: &GString) -> i64 {
        if let Some((_, n)) = self.live.seen.get(i).filter(|(k, _)| k == key) {
            return *n;
        }
        let n = self.number(&key.to_string());
        self.live.seen.truncate(i);
        self.live.seen.push((key.clone(), n));
        n
    }
}

#[godot_api(secondary)]
impl GSSimObjectives {
    /// Reads `objects` (the `GSObjective`s of the defs given to [method set_defs], in order) and the living (keys and
    /// positions, in participant order). Returns the places of the people whose teams and values the next tick needs,
    /// for [method set_rows]; the rest are in nobody's area. See [method ready].
    #[func]
    pub(crate) fn begin(
        &mut self,
        objects: AnyArray,
        keys: PackedStringArray,
        at: PackedVector3Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimObjectives.begin");
        self.people.clear();
        if keys.len() != at.len() {
            self.live.ok = false;
            godot_error!("GSSimObjectives: begin: the keys and positions do not match");
            return PackedInt32Array::new();
        }
        if !self.load_all(&objects) {
            return PackedInt32Array::new();
        }
        for (i, (key, &p)) in keys.as_slice().iter().zip(at.as_slice()).enumerate() {
            let key = self.seen(i, key);
            self.people.push(Person {
                key,
                at: vec3(p),
                team: 0,
                value: 0,
                may_capture: false,
                may_block: false,
            });
        }
        self.wanted()
    }

    /// The keys of the people at `places`, as [method begin] or `GSSimWorld.begin_objectives` returned them.
    #[func]
    pub(crate) fn keys_at(&self, places: PackedInt32Array) -> PackedStringArray {
        crate::calls::hit("GSSimObjectives.keys_at");
        places
            .as_slice()
            .iter()
            .map(|&i| self.key(self.people.get(place(i64::from(i))).map(|p| p.key)))
            .collect()
    }

    /// Whether the last [method begin] could read everything. False: nothing was written; run the script.
    #[func]
    pub(crate) fn ready(&self) -> bool {
        crate::calls::hit("GSSimObjectives.ready");
        self.live.ok
    }

    /// Four values (team, capture value, may capture, may block) for each place [method begin] returned.
    #[func]
    pub(crate) fn set_rows(&mut self, places: PackedInt32Array, rows: PackedInt32Array) {
        crate::calls::hit("GSSimObjectives.set_rows");
        let (rows, _) = rows.as_slice().as_chunks::<ROW>();
        for (&i, row) in places.as_slice().iter().zip(rows) {
            if let Some(p) = self.people.get_mut(place(i64::from(i))) {
                p.team = i64::from(row[0]);
                p.value = i64::from(row[1].max(0));
                p.may_capture = row[2] != 0;
                p.may_block = row[3] != 0;
            }
        }
    }

    /// Who an objective follows (a flag's carrier, who plants or defuses, a follower's leader) that the living did
    /// not list; [method add_person] those who live after all.
    #[func]
    pub(crate) fn absent(&self) -> PackedStringArray {
        crate::calls::hit("GSSimObjectives.absent");
        let mut followed = Vec::new();
        for o in &self.set.objectives {
            if !o.base.phase.finished() {
                o.followed(&mut followed);
            }
        }
        followed.retain(|&k| People(&self.people).get(k).is_none());
        followed.sort_unstable();
        followed.dedup();
        followed.iter().map(|&k| self.key(Some(k))).collect()
    }

    /// Someone alive the living did not list. They are followed, never counted in an area.
    #[func]
    pub(crate) fn add_person(&mut self, key: GString, at: Vector3, team: i64) {
        crate::calls::hit("GSSimObjectives.add_person");
        let key = self.number(&key.to_string());
        self.people.push(Person {
            key,
            at: vec3(at),
            team,
            value: 0,
            may_capture: false,
            may_block: false,
        });
    }

    /// Runs the objectives from place `from` on, each written back to its object, until one says something. Returns
    /// the place after it (the count when all ran), or -1 when there was nothing to run on. Act on
    /// [method take_events], then [method begin] again and go on, so the rest see what the handlers did.
    #[func]
    fn run_from(&mut self, from: i64, tick: i64) -> i64 {
        crate::calls::hit("GSSimObjectives.run_from");
        if !self.live.ok || self.live.rows.len() != self.set.objectives.len() {
            return -1;
        }
        self.events.clear();
        for i in place(from)..self.set.objectives.len() {
            self.set
                .advance_one(i, tick, People(&self.people), &mut self.events);
            self.store(i);
            if !self.events.is_empty() {
                return i as i64 + 1;
            }
        }
        self.set.objectives.len() as i64
    }
}

const _: () = assert!(FollowerState::Lost as i64 == 3);
