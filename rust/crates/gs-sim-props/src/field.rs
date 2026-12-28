//! The props themselves: one row each, by the index the map's list gives them. A row is never removed, so an index is the
//! prop's name on every machine; a new round [`Field::reset`]s them.

use crate::rules::{Def, Explode, Rules};
use crate::wind;
use gs_sim_math::Vec3;

/// Mass a blast's `force` is written for.
const BLAST_MASS: f64 = 40.0;
/// How near somebody has to be to push, in metres.
const CONTACT: f64 = 0.1;
/// How much stronger than the wind it came to rest in a gust has to be to wake a prop.
const GUST: f64 = 1.1;
/// Seconds a prop is slow before the budget may put it to sleep, so none is stopped at the top of its flight.
const SLOW_FOR: f64 = 0.3;

/// Where a body is this tick.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub at: Vec3,
    /// Its own axes in the world.
    pub axes: [Vec3; 3],
    pub velocity: Vec3,
    pub spin: Vec3,
    pub asleep: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            at: Vec3::default(),
            axes: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            velocity: Vec3::default(),
            spin: Vec3::default(),
            asleep: false,
        }
    }
}

impl Motion {
    /// False once the engine lost it: a body with a NaN in it never comes back.
    fn is_sound(&self) -> bool {
        sound(self.at) && sound(self.velocity) && sound(self.spin)
    }

    /// The nearest point to `to` of a box of `half` lying there.
    pub(crate) fn nearest(&self, half: Vec3, to: Vec3) -> Vec3 {
        let off = to - self.at;
        let [x, y, z] = self.axes;
        let on = |axis: Vec3, half: f32| axis.scale(f64::from(axis.dot(off).clamp(-half, half)));
        self.at + on(x, half.x) + on(y, half.y) + on(z, half.z)
    }

    /// Half the height such a box takes up.
    pub(crate) fn rise(&self, half: Vec3) -> f32 {
        let [x, y, z] = self.axes;
        (x.y * half.x).abs() + (y.y * half.y).abs() + (z.y * half.z).abs()
    }
}

/// Somebody who can walk into a prop.
#[derive(Clone, Copy, Debug)]
pub struct Person {
    pub feet: Vec3,
    pub velocity: Vec3,
    pub radius: f64,
    pub height: f64,
}

/// What the engine has to do to a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// Impulse (N s) at an offset from its middle; wakes it.
    Push {
        id: usize,
        impulse: Vec3,
        offset: Vec3,
    },
    Sleep(usize),
    Wake(usize),
    /// Let go of a frozen body.
    Thaw(usize),
    /// It is gone: no shape, not drawn.
    Hide(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Broke,
    Exploded,
    Ignited,
    /// It fell out of the map.
    Lost,
}

/// Something the game and the clients hear about.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub what: What,
    pub id: usize,
    pub at: Vec3,
    /// Where it was hit from, as a direction of travel; zero for none.
    pub along: Vec3,
    /// Who gets the credit; 0 is nobody.
    pub by: i64,
    /// What the pieces fly by, the same on every client.
    pub seed: u32,
}

#[derive(Clone, Debug)]
struct Row {
    def: Def,
    health: f64,
    gone: bool,
    frozen: bool,
    /// Seconds until it blows up.
    fuse: Option<f64>,
    burning: bool,
    by: i64,
    along: Vec3,
    now: Motion,
    /// It was pushed since the last tick, so its change of speed is no impact.
    kicked: bool,
    still: f64,
    /// Seconds it has been slow enough for the budget.
    slow: f64,
    /// It was put to sleep this tick.
    dozed: bool,
    /// The wind's push (m/s2) on it, and the strongest it lay still in: that one does not wake it.
    felt: f64,
    held: f64,
    /// It stands where the wind reaches, and seconds until the next look.
    open: bool,
    look_in: f64,
}

impl Row {
    fn new(def: Def) -> Self {
        Self {
            def,
            health: def.health,
            gone: false,
            frozen: def.frozen,
            fuse: None,
            burning: false,
            by: 0,
            along: Vec3::default(),
            now: Motion::default(),
            kicked: true,
            still: 0.0,
            slow: 0.0,
            dozed: false,
            felt: 0.0,
            held: 0.0,
            open: false,
            look_in: 0.0,
        }
    }
}

/// Everything a map's physics props do in a tick.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub rules: Rules,
    rows: Vec<Row>,
    orders: Vec<Order>,
    events: Vec<Event>,
    /// Scratch: the people by `x`, and the props the budget can put to sleep.
    people: Vec<Person>,
    slow: Vec<(f64, usize)>,
    awake: usize,
    next_look: usize,
    rolls: u32,
}

impl Field {
    /// Adds a prop; its index.
    pub fn add(&mut self, def: Def) -> usize {
        self.rows.push(Row::new(def));
        self.rows.len() - 1
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn def(&self, id: usize) -> Option<&Def> {
        self.rows.get(id).map(|r| &r.def)
    }

    /// Where it was at the last [`Field::step`] or [`Field::seen`].
    pub fn motion(&self, id: usize) -> Motion {
        self.rows.get(id).map_or_else(Motion::default, |r| r.now)
    }

    pub fn is_gone(&self, id: usize) -> bool {
        self.rows.get(id).is_none_or(|r| r.gone)
    }

    pub fn is_frozen(&self, id: usize) -> bool {
        self.rows.get(id).is_some_and(|r| r.frozen)
    }

    pub fn is_burning(&self, id: usize) -> bool {
        self.rows.get(id).is_some_and(|r| r.burning)
    }

    pub fn health(&self, id: usize) -> f64 {
        self.rows.get(id).map_or(0.0, |r| r.health)
    }

    /// Props awake after the last [`Field::step`].
    pub fn awake(&self) -> usize {
        self.awake
    }

    /// Everything back as the map has it.
    pub fn reset(&mut self) {
        for row in &mut self.rows {
            *row = Row::new(row.def);
        }
        self.orders.clear();
        self.events.clear();
    }

    /// What the bodies have to do since the last call.
    pub fn drain_orders(&mut self) -> impl Iterator<Item = Order> + '_ {
        self.orders.drain(..)
    }

    /// What happened since the last call.
    pub fn drain_events(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.events.drain(..)
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// Where a prop is, for whoever acts on it between two ticks.
    pub fn seen(&mut self, id: usize, now: Motion) {
        if let Some(row) = self.rows.get_mut(id).filter(|_| now.is_sound()) {
            row.now = now;
        }
    }

    /// One tick. `motions` has a row a prop; `wind` is m/s; `open` says whether the wind reaches a prop, and is asked
    /// at most [`Rules::shelter_checks`] times.
    pub fn step(
        &mut self,
        delta: f64,
        motions: &[Motion],
        people: &[Person],
        wind: Vec3,
        mut open: impl FnMut(usize, Vec3) -> bool,
    ) {
        self.people.clear();
        let there = people.iter().filter(|p| sound(p.feet) && sound(p.velocity));
        self.people.extend(there);
        self.people.sort_by(|a, b| a.feet.x.total_cmp(&b.feet.x));
        let reach = people.iter().fold(0.0, |far, p| p.radius.max(far));
        self.awake = 0;
        self.slow.clear();
        for (id, &now) in motions.iter().enumerate().take(self.rows.len()) {
            if self.rows[id].gone {
                continue;
            }
            self.rows[id].dozed = false;
            if !now.is_sound() {
                // Told of where it last was.
                self.remove(id, What::Lost);
                continue;
            }
            self.collide(id, now);
            if self.rows[id].gone || self.burnt_out(id, delta) || self.lost(id) {
                continue;
            }
            if self.rows[id].frozen {
                continue;
            }
            self.walked_into(id, reach);
            self.settle(id, delta);
        }
        self.blow(delta, wind, &mut open);
        self.keep_budget();
    }

    /// Takes where it is now, and the harm of what it ran into since.
    fn collide(&mut self, id: usize, now: Motion) {
        let rules = self.rules;
        let row = &mut self.rows[id];
        let jolt = f64::from((now.velocity - row.now.velocity).length());
        let hurts = !row.kicked && !row.frozen && !now.asleep && rules.impact_damage > 0.0;
        row.now = now;
        row.kicked = false;
        if hurts && jolt > rules.impact_min {
            let by = row.by;
            self.hurt(id, (jolt - rules.impact_min) * rules.impact_damage, by);
        }
    }

    /// Runs its fuse down. True when it blew up.
    fn burnt_out(&mut self, id: usize, delta: f64) -> bool {
        let Some(left) = self.rows[id].fuse.map(|f| f - delta) else {
            return false;
        };
        self.rows[id].fuse = Some(left);
        if left > 0.0 {
            return false;
        }
        self.end(id);
        true
    }

    fn lost(&mut self, id: usize) -> bool {
        if f64::from(self.rows[id].now.at.y) >= self.rules.kill_y {
            return false;
        }
        self.remove(id, What::Lost);
        true
    }

    /// The push of everybody walking against it. Nobody pushes what they stand on.
    fn walked_into(&mut self, id: usize, reach: f64) {
        let rules = &self.rules;
        let row = &mut self.rows[id];
        let (def, now) = (row.def, row.now);
        if rules.push_scale <= 0.0 || (rules.push_mass_max > 0.0 && def.mass > rules.push_mass_max)
        {
            return;
        }
        let half = Vec3::new(def.half.x.abs(), def.half.y.abs(), def.half.z.abs());
        let far = half.length() + (reach + CONTACT) as f32;
        let rise = now.rise(half);
        // Two who push the same way do not push twice as fast.
        let mut going = now.velocity;
        let first = self.people.partition_point(|p| p.feet.x < now.at.x - far);
        let pace = rules.push_scale * (rules.push_mass / def.mass.max(0.1)).min(1.0);
        for person in &self.people[first..] {
            if person.feet.x > now.at.x + far {
                break;
            }
            let (feet, head) = (person.feet.y, person.feet.y + person.height as f32);
            if feet > now.at.y + rise * 0.8 || head < now.at.y - rise {
                continue;
            }
            let from = Vec3::new(
                person.feet.x,
                now.at.y.clamp(feet, head.max(feet)),
                person.feet.z,
            );
            let mut out = now.nearest(half, from) - from;
            out.y = 0.0;
            if f64::from(out.length()) > person.radius + CONTACT {
                continue;
            }
            if out.length() < 0.01 {
                // They stand in it.
                out = Vec3::new(now.at.x - from.x, 0.0, now.at.z - from.z);
            }
            let gap = f64::from(out.length());
            if gap < 0.01 {
                continue;
            }
            let n = out.div_scalar(gap);
            let want = f64::from(person.velocity.dot(n)) * pace;
            let short = want - f64::from(going.dot(n));
            if want < 0.1 || short < 0.05 {
                continue;
            }
            going = going + n.scale(short);
            row.kicked = true;
            row.still = 0.0;
            self.orders.push(Order::Push {
                id,
                impulse: n.scale(short * def.mass),
                offset: Vec3::default(),
            });
        }
    }

    /// Puts it to sleep once it is still, and counts it when it is not.
    fn settle(&mut self, id: usize, delta: f64) {
        let row = &mut self.rows[id];
        if row.now.asleep {
            row.still = 0.0;
            row.slow = 0.0;
            return;
        }
        let speed = f64::from(row.now.velocity.length_squared());
        let calm = speed < 0.0025 && f64::from(row.now.spin.length_squared()) < 0.01;
        if calm {
            row.still += delta;
            row.held = row.held.max(std::mem::take(&mut row.felt));
        } else {
            row.still = 0.0;
            row.held = 0.0;
        }
        if self.rules.sleep_after > 0.0 && row.still >= self.rules.sleep_after {
            row.still = 0.0;
            row.dozed = true;
            self.orders.push(Order::Sleep(id));
            return;
        }
        self.awake += 1;
        if speed >= self.rules.budget_speed * self.rules.budget_speed {
            row.slow = 0.0;
            return;
        }
        row.slow += delta;
        if row.slow >= SLOW_FOR {
            self.slow.push((speed, id));
        }
    }

    fn blow(&mut self, delta: f64, wind: Vec3, open: &mut impl FnMut(usize, Vec3) -> bool) {
        let rules = self.rules;
        let count = self.rows.len();
        let blows = sound(wind) && wind.length_squared() >= 1.0;
        if count == 0 || rules.wind_scale <= 0.0 || !blows {
            return;
        }
        let mut looks = match rules.shelter_checks {
            0 => usize::MAX,
            n => n,
        };
        let from = self.next_look % count;
        for id in (from..count).chain(0..from) {
            let row = &mut self.rows[id];
            if row.gone || row.frozen || row.dozed {
                continue;
            }
            row.look_in -= delta;
            row.felt = 0.0;
            let going = if row.now.asleep {
                Vec3::default()
            } else {
                row.now.velocity
            };
            let push = wind::accel(&row.def, wind, going, rules.wind_scale);
            let strength = f64::from(push.length());
            let least = if row.now.asleep {
                rules.wind_wake.max(row.held * GUST)
            } else {
                0.2
            };
            if strength < least {
                continue;
            }
            if row.look_in <= 0.0 && looks > 0 {
                looks -= 1;
                row.look_in = rules.shelter_every;
                row.open = open(id, row.now.at);
                self.next_look = id + 1;
            }
            if !row.open {
                continue;
            }
            // It still counts as still: the wind alone keeps nothing awake that it cannot move.
            row.felt = strength;
            let speed = wind::gust(push, wind, going, delta);
            self.orders.push(Order::Push {
                id,
                impulse: speed.scale(row.def.mass),
                // It catches the wind above its middle, so it tips and tumbles.
                offset: Vec3::new(0.0, (row.def.half_height() * 0.3) as f32, 0.0),
            });
        }
    }

    fn keep_budget(&mut self) {
        let max = self.rules.awake_max;
        if max == 0 || self.awake <= max {
            return;
        }
        self.slow.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, id) in self.slow.iter().take(self.awake - max) {
            let row = &mut self.rows[id];
            row.held = row.held.max(row.felt);
            self.orders.push(Order::Sleep(id));
        }
        self.awake -= self.slow.len().min(self.awake - max);
    }

    /// A shot at `point` going along `direction`. False for a prop that is not there any more.
    pub fn shot(&mut self, id: usize, point: Vec3, direction: Vec3, damage: f64, by: i64) -> bool {
        if self.is_gone(id) || !(damage.is_finite() && sound(point) && sound(direction)) {
            return false;
        }
        let damage = damage.max(0.0);
        let rules = self.rules;
        let along = direction.normalized();
        self.rows[id].along = along;
        self.let_go(id);
        let mass = self.rows[id].def.mass;
        let speed = capped(
            damage * rules.shot_push / mass.max(0.1),
            rules.shot_speed_max,
        );
        self.push(id, along.scale(speed * mass), point - self.rows[id].now.at);
        self.hurt(id, damage, by);
        true
    }

    /// An impulse (N s) at an offset from its middle.
    pub fn push(&mut self, id: usize, impulse: Vec3, offset: Vec3) {
        if !(sound(impulse) && sound(offset)) {
            return;
        }
        let Some(row) = self.rows.get_mut(id).filter(|r| !r.gone && !r.frozen) else {
            return;
        };
        row.kicked = true;
        row.still = 0.0;
        self.orders.push(Order::Push {
            id,
            impulse,
            offset,
        });
    }

    /// Damage with no push. An explosive prop blows up at the end of its health, and burns shortly before.
    pub fn hurt(&mut self, id: usize, damage: f64, by: i64) {
        let share = self.rules.ignite_share;
        let Some(row) = self.rows.get_mut(id).filter(|r| !r.gone && damage > 0.0) else {
            return;
        };
        if by != 0 {
            row.by = by;
        }
        if row.def.health <= 0.0 {
            return;
        }
        row.health -= damage;
        if row.health <= 0.0 {
            self.end(id);
        } else if row.def.explode.is_some() && row.health < row.def.health * share {
            self.ignite(id, by, 0.0);
        }
    }

    /// Sets an explosive prop burning; it blows up after `seconds`, or after about the rules' time for 0.
    pub fn ignite(&mut self, id: usize, by: i64, seconds: f64) {
        let roll = self.roll(id);
        let burn = self.rules.burn_time;
        let Some(row) = self.rows.get_mut(id) else {
            return;
        };
        if row.gone || row.burning || row.def.explode.is_none() {
            return;
        }
        if by != 0 {
            row.by = by;
        }
        let seconds = if seconds > 0.0 {
            seconds
        } else {
            burn * (0.7 + 0.6 * share_of(roll))
        };
        row.burning = true;
        row.fuse = Some(row.fuse.map_or(seconds, |f| f.min(seconds)));
        let row = &self.rows[id];
        self.events.push(Event {
            what: What::Ignited,
            id,
            at: row.now.at,
            along: row.along,
            by: row.by,
            seed: roll,
        });
    }

    /// The props a blast at `at` can reach, for the caller to look which of them stand behind a wall.
    pub fn in_reach(&self, at: Vec3, radius: f64, found: &mut Vec<usize>) {
        found.clear();
        for (id, row) in self.rows.iter().enumerate() {
            if !row.gone && gap(row, at) < radius {
                found.push(id);
            }
        }
    }

    /// A blast's push and damage to one prop in its reach.
    pub fn blast(&mut self, id: usize, at: Vec3, blast: Explode, by: i64) {
        let real = sound(at)
            && [blast.radius, blast.force, blast.damage]
                .iter()
                .all(|x| x.is_finite());
        if self.is_gone(id) || !real || blast.radius <= 0.0 {
            return;
        }
        let rules = self.rules;
        let near = 1.0 - gap(&self.rows[id], at) / blast.radius;
        if near <= 0.0 {
            return;
        }
        self.let_go(id);
        let row = &mut self.rows[id];
        let away = (row.now.at - at).normalized();
        let up = Vec3::new(0.0, rules.blast_lift as f32, 0.0);
        let way = (away + up).normalized();
        let mass = row.def.mass.max(0.1);
        // A light prop flies further, though not without end.
        let speed = blast.force * near * (BLAST_MASS / mass).sqrt().min(2.0);
        row.along = way;
        let offset = Vec3::new(0.0, (-row.def.half_height() * 0.4) as f32, 0.0);
        self.push(
            id,
            way.scale(capped(speed, rules.blast_speed_max) * mass),
            offset,
        );
        let harm = blast.damage * near * rules.blast_damage;
        let row = &mut self.rows[id];
        if row.def.explode.is_none() || row.def.health <= 0.0 || harm < row.health {
            self.hurt(id, harm, by);
            return;
        }
        if by != 0 {
            row.by = by;
        }
        let share = share_of(self.roll(id));
        let wait = rules.chain_min + (rules.chain_max - rules.chain_min) * share;
        let row = &mut self.rows[id];
        row.fuse = Some(row.fuse.map_or(wait, |f| f.min(wait)));
    }

    /// Lets a frozen prop go.
    pub fn let_go(&mut self, id: usize) {
        if let Some(row) = self.rows.get_mut(id).filter(|r| r.frozen && !r.gone) {
            row.frozen = false;
            row.kicked = true;
            self.orders.push(Order::Thaw(id));
        }
    }

    /// It blows up or breaks.
    fn end(&mut self, id: usize) {
        let what = match self.rows[id].def.explode {
            Some(_) => What::Exploded,
            None => What::Broke,
        };
        self.remove(id, what);
    }

    fn remove(&mut self, id: usize, what: What) {
        let seed = self.roll(id);
        let row = &mut self.rows[id];
        row.gone = true;
        row.burning = false;
        row.fuse = None;
        let (at, along, by) = (row.now.at, row.along, row.by);
        let reach = row.def.half_width().max(row.def.half_height()) + 0.6;
        self.orders.push(Order::Hide(id));
        self.events.push(Event {
            what,
            id,
            at,
            along,
            by,
            seed,
        });
        // What leaned on it has to fall.
        for (other, row) in self.rows.iter().enumerate() {
            if !row.gone && !row.frozen && row.now.asleep && gap(row, at) < reach {
                self.orders.push(Order::Wake(other));
            }
        }
    }

    fn roll(&mut self, id: usize) -> u32 {
        self.rolls = self.rolls.wrapping_add(0x9E37_79B9);
        let mut x = self.rolls ^ (id as u32).wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 16)).wrapping_mul(0x045D_9F3B);
        x = (x ^ (x >> 16)).wrapping_mul(0x045D_9F3B);
        x ^ (x >> 16)
    }
}

/// Metres between a point and a prop's near side.
fn gap(row: &Row, at: Vec3) -> f64 {
    let half = row.def.half_width().min(row.def.half_height());
    (f64::from((row.now.at - at).length()) - half).max(0.0)
}

fn sound(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn capped(value: f64, most: f64) -> f64 {
    if most > 0.0 { value.min(most) } else { value }
}

fn share_of(roll: u32) -> f64 {
    f64::from(roll) / f64::from(u32::MAX)
}

#[cfg(test)]
#[path = "field_tests.rs"]
mod tests;
