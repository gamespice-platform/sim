//! An eating game's world tick as pure functions: a monster of round pieces steered at a pointer, slowed by its mass,
//! kept in the arena, out of the rocks and off its own other pieces.
//!
//! The scripts are the spec (Hungario's `hungry_world.gd`, GameSpice 2D's `GS2DMotor` in its blob mode over a plain
//! `GS2DBodyFlat`) and the answer is theirs to the bit, because a client predicts with the same scripts. So positions,
//! velocities and directions are `f32` in the engine's order, script floats are `f64`, and a script float that scales
//! a vector is narrowed first, as the engine does.

pub mod bot;
pub mod crumbs;
pub mod rocks;
pub mod scatter;
#[cfg(test)]
mod tests;

/// `GS2DAdminModifiers`' bits.
pub const NOCLIP: i64 = 1;
pub const FREEZE: i64 = 2;
const SPEED_SHIFT: i64 = 2;
const SPEED_MASK: i64 = 0b111 << SPEED_SHIFT;
pub const ADMIN_ALL: i64 = NOCLIP | FREEZE | SPEED_MASK;
const SPEED_STEPS: [f64; 6] = [0.25, 0.5, 0.75, 1.5, 2.0, 3.0];

/// The engine's `CMP_EPSILON`.
const EPSILON: f64 = 0.00001;

/// The engine's `Vector2`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f32,
    pub y: f32,
}

impl V2 {
    pub const ZERO: V2 = V2 { x: 0.0, y: 0.0 };
    pub const RIGHT: V2 = V2 { x: 1.0, y: 0.0 };

    pub fn new(x: f32, y: f32) -> Self {
        V2 { x, y }
    }

    pub fn plus(self, o: V2) -> V2 {
        V2::new(self.x + o.x, self.y + o.y)
    }

    pub fn minus(self, o: V2) -> V2 {
        V2::new(self.x - o.x, self.y - o.y)
    }

    /// Times a script float.
    pub fn times(self, by: f64) -> V2 {
        let by = by as f32;
        V2::new(self.x * by, self.y * by)
    }

    /// Over a script float.
    pub fn over(self, by: f64) -> V2 {
        let by = by as f32;
        V2::new(self.x / by, self.y / by)
    }

    pub fn dot(self, o: V2) -> f32 {
        self.x * o.x + self.y * o.y
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn normalized(self) -> V2 {
        let squared = self.dot(self);
        if squared == 0.0 {
            return self;
        }
        let length = squared.sqrt();
        V2::new(self.x / length, self.y / length)
    }

    pub fn slide(self, normal: V2) -> V2 {
        let into = self.dot(normal);
        V2::new(self.x - normal.x * into, self.y - normal.y * into)
    }

    pub fn from_angle(angle: f64) -> V2 {
        let angle = angle as f32;
        V2::new(angle.cos(), angle.sin())
    }

    pub fn angle(self) -> f32 {
        self.y.atan2(self.x)
    }

    /// The engine's `is_equal_approx`.
    pub fn near(self, o: V2) -> bool {
        near32(self.x, o.x) && near32(self.y, o.y)
    }
}

fn near32(a: f32, b: f32) -> bool {
    if a == b {
        return true;
    }
    let least = EPSILON as f32;
    (a - b).abs() < (least * a.abs()).max(least)
}

/// The script's `is_equal_approx`.
pub fn near(a: f64, b: f64) -> bool {
    if a == b {
        return true;
    }
    (a - b).abs() < (EPSILON * a.abs()).max(EPSILON)
}

/// The script's `clampf`: the lower bound wins when the range is empty.
pub fn clampf(v: f64, low: f64, high: f64) -> f64 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

/// A rectangle by its corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub min: V2,
    pub max: V2,
}

impl Bounds {
    pub fn new(at: V2, size: V2) -> Self {
        Bounds {
            min: at,
            max: at.plus(size),
        }
    }

    /// `GS2DArena.clamp_position`.
    pub fn clamp(&self, at: V2, radius: f64) -> V2 {
        V2::new(
            clampf(
                f64::from(at.x),
                f64::from(self.min.x) + radius,
                f64::from(self.max.x) - radius,
            ) as f32,
            clampf(
                f64::from(at.y),
                f64::from(self.min.y) + radius,
                f64::from(self.max.y) - radius,
            ) as f32,
        )
    }

    /// `GS2DBodyFlat._clamp_to_bounds`: an axis narrower than the piece is centred.
    pub fn hold(&self, at: V2, radius: f64) -> V2 {
        fn axis(at: f32, min: f32, max: f32, radius: f64) -> f32 {
            let (min, max) = (f64::from(min), f64::from(max));
            let (low, high) = (min + radius, max - radius);
            if low > high {
                ((min + max) * 0.5) as f32
            } else {
                clampf(f64::from(at), low, high) as f32
            }
        }
        V2::new(
            axis(at.x, self.min.x, self.max.x, radius),
            axis(at.y, self.min.y, self.max.y, radius),
        )
    }

    /// `GS2DBodyFlat._bounds_normal`.
    pub fn normal(&self, at: V2, radius: f64) -> V2 {
        fn axis(at: f32, min: f32, max: f32, radius: f64) -> f32 {
            let at = f64::from(at);
            if at - radius < f64::from(min) {
                1.0
            } else if at + radius > f64::from(max) {
                -1.0
            } else {
                0.0
            }
        }
        V2::new(
            axis(at.x, self.min.x, self.max.x, radius),
            axis(at.y, self.min.y, self.max.y, radius),
        )
        .normalized()
    }
}

/// `GS2DMassRules` and the blob part of `GS2DTunables`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    pub base_radius: f64,
    pub radius_exponent: f64,
    pub base_speed_scale: f64,
    pub speed_exponent: f64,
    pub min_speed_scale: f64,
    pub decay_per_second: f64,
    pub decay_floor: f64,
    pub friction: f64,
    pub boost_multiplier: f64,
    pub boost_mass_cost: f64,
    pub dead_reach: f64,
    pub full_speed_reach: f64,
    pub face_velocity: bool,
    pub face_min_speed: f64,
    /// The furthest a piece's own pointer is told to be.
    pub max_reach: f64,
}

impl Rules {
    /// How many numbers [`Rules::from_row`] takes.
    pub const ROW: usize = 15;

    /// The rules in field order; `face_velocity` is any number but 0. `None` for a row of another length.
    pub fn from_row(row: &[f64]) -> Option<Self> {
        let &[
            base_radius,
            radius_exponent,
            base_speed_scale,
            speed_exponent,
            min_speed_scale,
            decay_per_second,
            decay_floor,
            friction,
            boost_multiplier,
            boost_mass_cost,
            dead_reach,
            full_speed_reach,
            face_velocity,
            face_min_speed,
            max_reach,
        ] = row
        else {
            return None;
        };
        Some(Rules {
            base_radius,
            radius_exponent,
            base_speed_scale,
            speed_exponent,
            min_speed_scale,
            decay_per_second,
            decay_floor,
            friction,
            boost_multiplier,
            boost_mass_cost,
            dead_reach,
            full_speed_reach,
            face_velocity: face_velocity != 0.0,
            face_min_speed,
            max_reach,
        })
    }

    pub fn radius_for(&self, mass: f64) -> f64 {
        self.base_radius * mass.max(0.0001).powf(self.radius_exponent)
    }

    pub fn speed_scale(&self, mass: f64) -> f64 {
        if self.speed_exponent <= 0.0 {
            return self.base_speed_scale;
        }
        let scale = self.base_speed_scale * mass.max(1.0).powf(-self.speed_exponent);
        self.min_speed_scale.max(scale)
    }

    pub fn decay(&self, mass: f64, delta: f64) -> f64 {
        if self.decay_per_second <= 0.0 || mass <= self.decay_floor {
            return mass;
        }
        self.decay_floor
            .max(mass * (1.0 - self.decay_per_second).powf(delta))
    }
}

/// `GS2DAdminModifiers.bits_speed`.
pub fn admin_speed(bits: i64) -> f64 {
    let step = (bits & SPEED_MASK) >> SPEED_SHIFT;
    usize::try_from(step - 1)
        .ok()
        .and_then(|i| SPEED_STEPS.get(i))
        .copied()
        .unwrap_or(1.0)
}

/// Where a tick happens.
#[derive(Clone, Debug, Default)]
pub struct Place {
    /// What `GS2DArena` clamps to.
    pub arena: Bounds,
    /// What the motor's body clamps to; `None` for a body without bounds.
    pub body: Option<Bounds>,
    /// Rocks: centre and radius.
    pub rocks: Vec<(V2, f32)>,
    pub delta: f64,
    pub tick: i64,
}

/// What one monster asked for this tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Order {
    pub aim: V2,
    pub reach: f64,
    pub boost: bool,
    /// The top speed with the monster's own multiplier in it.
    pub max_speed: f64,
}

/// One piece of a monster.
#[derive(Clone, Copy, Debug, Default)]
pub struct Piece {
    pub id: i64,
    pub merge_tick: i64,
    pub at: V2,
    pub velocity: V2,
    pub facing: f64,
    pub radius: f64,
    pub mass: f64,
    pub active: bool,
    pub admin: i64,
}

/// `HungryMonster.centre`: the middle of the mass.
pub fn centre(pieces: &[Piece]) -> V2 {
    let mut total = 0.0;
    let mut sum = V2::ZERO;
    for piece in pieces {
        sum = sum.plus(piece.at.times(piece.mass));
        total += piece.mass;
    }
    if total <= 0.0 {
        return V2::ZERO;
    }
    sum.over(total)
}

/// One monster's tick: every piece steered at the same pointer, then its pieces pushed apart.
pub fn roam(place: &Place, rules: &Rules, order: &Order, pieces: &mut [Piece]) {
    let pointer = centre(pieces).plus(order.aim.times(order.reach));
    roam_towards(place, rules, order, pointer, pieces);
    separate(place, pieces);
}

/// Every piece steered at `pointer` and out of the rocks, without pushing them apart.
pub fn roam_towards(
    place: &Place,
    rules: &Rules,
    order: &Order,
    pointer: V2,
    pieces: &mut [Piece],
) {
    for piece in pieces.iter_mut() {
        let offset = pointer.minus(piece.at);
        let (aim, reach) = if f64::from(offset.dot(offset)) <= 0.000001 {
            (V2::ZERO, 0.0)
        } else {
            (
                offset.normalized(),
                f64::from(offset.length()).min(rules.max_reach),
            )
        };
        drive(place, rules, order, aim, reach, piece);
        unblock(place, piece);
    }
}

/// `GS2DMotor.simulate` for a blob.
fn drive(place: &Place, rules: &Rules, order: &Order, aim: V2, reach: f64, piece: &mut Piece) {
    if !piece.active {
        return;
    }
    piece.mass = rules.decay(piece.mass, place.delta);
    piece.radius = rules.radius_for(piece.mass);
    if piece.admin & FREEZE != 0 {
        piece.velocity = V2::ZERO;
        return;
    }
    steer(place, rules, order, aim, reach, piece);
    travel(place, piece);
    if aim != V2::ZERO {
        piece.facing = f64::from(aim.angle());
    } else if rules.face_velocity && f64::from(piece.velocity.length()) >= rules.face_min_speed {
        piece.facing = f64::from(piece.velocity.angle());
    }
}

/// `GS2DMotor._simulate_blob`.
fn steer(place: &Place, rules: &Rules, order: &Order, aim: V2, reach: f64, piece: &mut Piece) {
    let wish = if aim == V2::ZERO || reach <= rules.dead_reach {
        V2::ZERO
    } else {
        let range = (rules.full_speed_reach - rules.dead_reach).max(0.001);
        aim.normalized()
            .times(clampf((reach - rules.dead_reach) / range, 0.0, 1.0))
    };
    if wish == V2::ZERO {
        brake(rules.friction * place.delta, piece);
        return;
    }
    let mut limit = order.max_speed * rules.speed_scale(piece.mass);
    if order.boost {
        limit *= rules.boost_multiplier;
    }
    piece.velocity = wish.times(limit * admin_speed(piece.admin));
    if order.boost && rules.boost_mass_cost > 0.0 {
        piece.mass = (piece.mass - rules.boost_mass_cost * place.delta).max(1.0);
        piece.radius = rules.radius_for(piece.mass);
    }
}

fn brake(drop: f64, piece: &mut Piece) {
    let speed = f64::from(piece.velocity.length());
    piece.velocity = if speed <= 0.0001 || drop >= speed {
        V2::ZERO
    } else {
        piece.velocity.times((speed - drop) / speed)
    };
}

/// `GS2DMotor._integrate` over a flat body without obstacles that slides along its walls.
fn travel(place: &Place, piece: &mut Piece) {
    let motion = piece.velocity.times(place.delta);
    if motion == V2::ZERO {
        return;
    }
    let target = piece.at.plus(motion);
    let Some(body) = &place.body else {
        piece.at = target;
        return;
    };
    let held = body.hold(target, piece.radius);
    if piece.admin & NOCLIP != 0 {
        piece.at = held;
        return;
    }
    if held.near(target) {
        piece.at = target;
        return;
    }
    let normal = body.normal(target, piece.radius);
    piece.at = held;
    if normal != V2::ZERO {
        piece.velocity = piece.velocity.slide(normal);
    }
}

/// `HungryWorld.block_piece`: out of the rocks, then back inside the arena.
fn unblock(place: &Place, piece: &mut Piece) {
    if piece.admin & NOCLIP != 0 {
        return;
    }
    let mut moved = false;
    for &(rock, size) in &place.rocks {
        let clearance = f64::from(size) + piece.radius;
        let away = piece.at.minus(rock);
        let distance = f64::from(away.length());
        if distance >= clearance {
            continue;
        }
        let normal = if distance > 0.001 {
            away.over(distance)
        } else {
            V2::RIGHT
        };
        piece.at = rock.plus(normal.times(clearance));
        moved = true;
        let into = piece.velocity.dot(normal);
        if into < 0.0 {
            piece.velocity = piece.velocity.minus(normal.times(f64::from(into)));
        }
    }
    if moved {
        piece.at = place.arena.clamp(piece.at, piece.radius);
    }
}

/// `HungryWorld._separate`: a monster's pieces off each other until they may merge.
pub fn separate(place: &Place, pieces: &mut [Piece]) {
    let give = (place.delta * 12.0).min(1.0);
    for a in 0..pieces.len() {
        for b in a + 1..pieces.len() {
            let (mut first, mut second) = (pieces[a], pieces[b]);
            if place.tick >= first.merge_tick && place.tick >= second.merge_tick {
                continue;
            }
            let offset = second.at.minus(first.at);
            let distance = f64::from(offset.length());
            let wanted = first.radius + second.radius;
            if distance >= wanted {
                continue;
            }
            let away = if distance > 0.0001 {
                offset.over(distance)
            } else {
                V2::from_angle(first.id as f64 * 0.7)
            };
            let push = away.times((wanted - distance) * 0.5 * give);
            first.at = place.arena.clamp(first.at.minus(push), first.radius);
            second.at = place.arena.clamp(second.at.plus(push), second.radius);
            pieces[a] = first;
            pieces[b] = second;
        }
    }
}

/// A piece as an eater or a meal.
#[derive(Clone, Copy, Debug, Default)]
pub struct Diner {
    pub id: i64,
    pub owner: i64,
    pub at: V2,
    pub radius: f64,
    pub mass: f64,
    /// Neither eats nor is eaten.
    pub protected: bool,
    /// How many times a meal's mass it must have.
    pub ratio: f64,
}

/// Whether `eater` may eat `meal` where both stand: another owner's, small enough, its centre covered.
pub fn eats(eater: &Diner, meal: &Diner, overlap: f64) -> bool {
    eater.owner != meal.owner
        && !eater.protected
        && !meal.protected
        && eater.mass >= meal.mass * eater.ratio
        && f64::from(eater.at.minus(meal.at).length()) <= eater.radius * overlap
}

/// The place in `diners` of the first that could eat another one, or `None`. `diners` are in the order they eat in.
pub fn first_hunter(diners: &[Diner], overlap: f64) -> Option<usize> {
    diners
        .iter()
        .position(|eater| !eater.protected && diners.iter().any(|meal| eats(eater, meal, overlap)))
}

/// The place in `masses` of the piece a rider sits on: the biggest, near-ties to the lower id.
pub fn rider(masses: &[(i64, f64)]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, &(id, mass)) in masses.iter().enumerate() {
        let better = best.is_none_or(|b| {
            let (best_id, best_mass) = masses[b];
            mass > best_mass || (near(mass, best_mass) && id < best_id)
        });
        if better {
            best = Some(i);
        }
    }
    best
}
