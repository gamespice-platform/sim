//! How a stand-in hides: picks a place, walks there as the piece, keeps still, runs when shot.

use super::gather::{EYE, Who, gv, v3, val};
use super::minds::{HIDING, Mind, Mode, Place, Press, SEEKING, Scene};
use crate::roster_tick::field;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::Vec3;

/// How often the standing-still clock is read, in ticks.
const METER_EVERY: i64 = 8;
/// How long after a hunter was last seen a hidden piece still counts as watched, in seconds.
const WATCHED: f64 = 3.0;

/// How far a prop runs for a place out of sight, and how far from the hunter it must be.
const FLEE_WITHIN: f64 = 25.0;
const FLEE_CLEAR: f64 = 7.0;
static FLEE: Stock = Stock::new("ph_bots.gd", &["_on_flee_asked"]);

fn place(answer: &Variant) -> Option<Place> {
    let row = answer
        .try_to::<AnyDictionary>()
        .ok()
        .filter(|r| !r.is_empty())?;
    Some(Place {
        at: v3(val::<Vector3>(&row, "at")?),
        kind: row.get(&"kind".to_variant())?.stringify().to_string(),
        prop: val::<i64>(&row, "prop").unwrap_or(-1) as i32,
        row,
    })
}

impl Scene<'_> {
    pub(super) fn hide(&mut self, me: &Who, mind: &mut Mind, press: &mut Press) {
        if mind.spot.is_none()
            && (self.now < mind.retry_at || !self.pick_spot(me, mind, f64::INFINITY, ""))
        {
            return;
        }
        if self.phase == SEEKING {
            self.watch_for_hunters(me, mind);
        }
        let Some(spot) = mind.spot.clone() else {
            return;
        };
        let mut worn = me.disguised.then(|| me.kind.clone());
        // Early, once: walk the rest of the way as the piece.
        if self.phase == HIDING
            && worn.is_none()
            && !mind.early
            && self.elapsed >= self.skill.disguise_delay
        {
            mind.early = true;
            if self.wear(me, &spot) {
                worn = Some(spot.kind.clone());
            }
        }
        // Late: a moving chair is a risk, a person is certain death.
        if self.phase == SEEKING && worn.is_none() && self.wear(me, &spot) {
            worn = Some(spot.kind.clone());
        }
        if mind.mode == Mode::Hidden {
            press.stand();
            if self.phase == SEEKING {
                self.hidden_tick(me, mind, press, worn.as_deref().unwrap_or(""));
            }
            return;
        }
        let sprint = mind.sprint;
        if !self.walk_to(me, mind, press, spot.at, sprint, true) {
            return;
        }
        press.stand();
        mind.sprint = false;
        if worn.as_deref() != Some(spot.kind.as_str()) && !self.wear(me, &spot) {
            mind.bad.push(spot.prop);
            mind.spot = None;
            return;
        }
        let k = self.k;
        self.ask(&k._settle, &[me.object.to_variant(), spot.row.to_variant()]);
        mind.mode = Mode::Hidden;
        mind.settled_at = self.now;
    }

    fn wear(&mut self, me: &Who, spot: &Place) -> bool {
        let k = self.k;
        self.ask(&k._become, &[me.object.to_variant(), spot.row.to_variant()])
            .booleanize()
    }

    /// The script picks the place: `_pick_spot(player, near, kind, taken, bad, retries)` answers
    /// `[place or {}, retries, how long to wait]`.
    pub(super) fn pick_spot(&mut self, me: &Who, mind: &mut Mind, near: f64, kind: &str) -> bool {
        let k = self.k;
        let taken: PackedVector3Array = self
            .taken
            .iter()
            .filter(|(id, _)| *id != me.id)
            .map(|(_, at)| gv(*at))
            .collect();
        let bad = PackedInt32Array::from(mind.bad.as_slice());
        let answer = self.ask(
            &k._pick_spot,
            &[
                me.object.to_variant(),
                near.to_variant(),
                StringName::from(kind).to_variant(),
                taken.to_variant(),
                bad.to_variant(),
                mind.retries.to_variant(),
            ],
        );
        let Ok(answer) = answer.try_to::<AnyArray>() else {
            return false;
        };
        if let Some(retries) = answer.get(1).and_then(|v| v.try_to::<i64>().ok()) {
            mind.retries = retries;
        }
        let Some(spot) = answer.get(0).as_ref().and_then(place) else {
            mind.retry_at = self.now
                + answer
                    .get(2)
                    .and_then(|v| v.try_to_relaxed::<f64>().ok())
                    .unwrap_or(1.0);
            return false;
        };
        self.taken.retain(|(id, _)| *id != me.id);
        self.taken.push((me.id.clone(), spot.at));
        mind.spot = Some(spot);
        mind.mode = Mode::Going;
        mind.legs.drop_path();
        true
    }

    fn watch_for_hunters(&mut self, me: &Who, mind: &mut Mind) {
        if (self.tick + me.entity) % 4 != 0 {
            return;
        }
        let people = self.people;
        for w in people.iter().filter(|w| !w.hides && w.alive && !w.watching) {
            if f64::from(me.eye.distance_to(w.eye)) <= self.skill.sight
                && self.sight.clear(me.eye, w.eye)
            {
                mind.hunter_seen_at = self.now;
                mind.hunter_at = Some(w.at);
                return;
            }
        }
    }

    /// Where a prop runs from `threat`: the script's place its `eye` cannot see (`GSBotHiding.flee_spot`), else straight away.
    fn flee(&mut self, me: &Who, threat: Vec3, eye: Vec3) -> Variant {
        let flat = |to: Vec3, from: Vec3| Vec3::new(to.x - from.x, 0.0, to.z - from.z);
        let away = flat(me.at, threat).normalized();
        let spots: Option<AnyArray> = field(&self.script, &self.k.spots);
        let (mut best, mut best_score) = (None, f64::NEG_INFINITY);
        for spot in spots.iter().flat_map(|spots| spots.iter_shared()) {
            let Ok(row) = spot.try_to::<AnyDictionary>() else {
                continue;
            };
            let Some(at) = val::<Vector3>(&row, "at").map(v3) else {
                continue;
            };
            let from_me = f64::from(at.distance_to(me.at));
            if from_me > FLEE_WITHIN
                || from_me < 2.0
                || f64::from(at.distance_to(threat)) < FLEE_CLEAR
            {
                continue;
            }
            // Never past the hunter to get there.
            let along = f64::from(flat(at, me.at).normalized().dot(away));
            if along < -0.2 {
                continue;
            }
            let exposure = val::<f64>(&row, "exposure").unwrap_or(0.0);
            let score = (1.0 - exposure) * 2.0 + along - from_me / FLEE_WITHIN;
            if score <= best_score || self.sight.clear(eye, at + Vec3::new(0.0, 0.5, 0.0)) {
                continue;
            }
            (best, best_score) = (Some(spot), score);
        }
        if let Some(spot) = best {
            return spot;
        }
        let off = flat(me.at, threat);
        let way = if f64::from(off.length_squared()) > 0.0001 {
            off.normalized()
        } else {
            Vec3::new(0.0, 0.0, -1.0)
        };
        let to = me.at + Vec3::new(way.x * 8.0, way.y * 8.0, way.z * 8.0);
        let at = gv(self.closest(to));
        let kind = StringName::from(me.kind.as_str());
        vdict! {"at" => at, "prop" => -1_i64, "kind" => &kind, "yaw" => me.yaw, "kin" => 1_i64}
            .to_variant()
    }

    fn hidden_tick(&mut self, me: &Who, mind: &mut Mind, press: &mut Press, kind: &str) {
        let k = self.k;
        let unseen = self.now - mind.hunter_seen_at;
        if let Some(at) = mind.hunter_at
            && unseen < self.skill.memory + 4.0
        {
            self.look(me, mind, press, at + Vec3::new(0.0, 1.2, 0.0));
        }
        // Lower health under the same maximum is a shot; a new disguise changes the maximum.
        let was = mind.health.replace((me.health, me.max_health));
        if let Some((health, top)) = was
            && top == me.max_health
            && me.health < health - 0.01
        {
            let threat = mind.hunter_at.unwrap_or(me.at + Vec3::new(0.0, 0.0, 1.0));
            let eye = threat + Vec3::new(0.0, EYE, 0.0);
            let answer = if FLEE.extends(&self.script) && FLEE.own(&self.script) == 0 {
                self.flee(me, threat, eye)
            } else {
                self.ask(
                    &k._on_flee_asked,
                    &[
                        me.object.to_variant(),
                        gv(threat).to_variant(),
                        gv(eye).to_variant(),
                    ],
                )
            };
            if let Some(spot) = place(&answer) {
                self.taken.retain(|(id, _)| *id != me.id);
                self.taken.push((me.id.clone(), spot.at));
                mind.spot = Some(spot);
            }
            mind.mode = Mode::Fleeing;
            mind.sprint = true;
            mind.legs.drop_path();
            return;
        }
        let every = self.skill.relocate_seconds;
        let restless = every > 0.0 && unseen > 8.0 && mind.stream.next_unit() < self.dt / every;
        let due = unseen >= WATCHED && self.now - mind.shuffled_at > 4.0;
        let hot = due
            && (restless
                || ((self.tick + me.entity) % METER_EVERY == 0
                    && super::hunter::meter(k, &self.script, &me.id, self.now) > 0.8));
        if hot {
            mind.shuffled_at = self.now;
            let keep = mind.spot.take();
            let reach = self.skill.relocate_range;
            if !self.pick_spot(me, mind, reach, kind) && !self.pick_spot(me, mind, reach, "") {
                mind.spot = keep;
                mind.mode = Mode::Hidden;
            }
            return;
        }
        if mind.stream.next_unit() < self.dt / 240.0 && unseen > 30.0 {
            self.ask(&k._on_shout_asked, &[me.object.to_variant()]);
        }
    }
}
