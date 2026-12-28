//! How a stand-in races a Wipeout course: plain numbers in, one command out. The engine side is `runners.rs`.
//! Every draw is per bot, point and attempt, so a run is the same on every machine that plays it.

use gs_sim_brain::num::{Stream, mix};
use gs_sim_brain::{Aim, View};
use gs_sim_course::{Deck, Pace, Point, Route};
use gs_sim_hazards::{Hazards, Run};
use gs_sim_math::{Vec3, clampf, rad_to_deg};

/// `GSFpsCommand` buttons.
pub(super) const JUMP: i64 = 1;
pub(super) const CROUCH: i64 = 2;
pub(super) const WALK: i64 = 8;
/// How many ticks a runner takes to run up for a jump.
const RUNUP_TICKS: i64 = 9;
/// How much of a second a span may be off by and still be clear.
const SPAN_SLACK: f64 = 0.25;
/// How far past the middle of a landing a runner aims.
const LAND_PAST: f64 = 0.3;
/// How much more speed than a jump needs is spare.
const TAKEOFF_SPARE: f64 = 1.3;
/// How far off a tile column still counts as in line with it.
const TILE_LINED_UP: f64 = 0.3;
/// How long a runner waits at its own column before it looks at the others, in seconds.
const TILE_PATIENCE: f64 = 1.5;
/// How strict a crossing is held to by someone already standing on a tile.
const TILE_ON_SLACK: f64 = 0.4;

/// The rules of the course that a stand-in reckons with.
#[derive(Clone, Copy, Default)]
pub(super) struct Rules {
    pub run_speed: f64,
    pub walk_scale: f64,
    pub gravity: f64,
    pub jump_height: f64,
    pub hop_speed: f64,
    pub ground_brake: f64,
    pub tile_start: f64,
    pub tile_margin: f64,
}

/// How badly the field races (`WoRacer`), the match's mistakes already in it.
#[derive(Clone, Copy, Default)]
pub(super) struct Skill {
    pub fumble: f64,
    pub rash: f64,
    pub timing: f64,
    pub landing: f64,
    pub hop_miss: f64,
    pub risk: f64,
    pub variety: f64,
    pub recover: f64,
    pub reaction: f64,
}

/// The match's named streams' own keys.
#[derive(Clone, Copy, Default)]
pub(super) struct Draws {
    pub skill: i64,
    pub fumble: i64,
    pub rash: i64,
    pub timing: i64,
    pub hop: i64,
    pub risk: i64,
}

/// What someone stands on.
#[derive(Clone, Copy, Default)]
pub(super) struct Ground {
    pub piece: usize,
    pub sub: i64,
    /// The columns of a tile grid; 0 is not one.
    pub cols: i64,
    pub turntable: bool,
    pub carries: bool,
    /// How far it moves whoever stands on it this tick.
    pub carry: Vec3,
}

impl Ground {
    fn on_tile(&self) -> bool {
        self.cols > 0
    }
}

/// One person on the course, as they are before the tick.
#[derive(Clone, Default)]
pub(super) struct Body {
    pub at: Vec3,
    pub velocity: Vec3,
    pub yaw: f64,
    pub pitch: f64,
    pub grounded: bool,
    pub bot: bool,
    pub alive: bool,
    pub watching: bool,
    pub finished: bool,
    pub entity: i64,
    pub falls: i64,
    pub ground: Ground,
}

impl Body {
    /// Whether a runner has to reckon with this person: solid to it, and still racing.
    fn in_the_way(&self) -> bool {
        !self.bot && self.alive && !self.watching && !self.finished
    }
}

/// What a stand-in presses this tick.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    pub x: f64,
    pub y: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub buttons: i64,
}

impl Press {
    fn go(&mut self, x: f64, y: f64) {
        (self.x, self.y) = (x, y);
    }

    fn stop(&mut self) {
        self.go(0.0, 0.0);
    }

    fn moving(&self) -> bool {
        self.x != 0.0 || self.y != 0.0
    }

    fn face(&mut self, way: Vec3) {
        self.yaw = yaw_of(way);
    }

    fn heading(&self) -> Vec3 {
        heading(self.yaw)
    }
}

/// Where a runner was when it was last looked at for being stuck.
#[derive(Clone, Copy)]
struct Mark {
    at: Vec3,
    tick: i64,
    release: i64,
}

/// One stand-in's memory.
#[derive(Clone)]
pub(super) struct Runner {
    pub route: i64,
    pub wait: i64,
    runup: i64,
    mark: Option<Mark>,
    /// How much worse or better than its preset this one races.
    pub factor: f64,
    plan_index: i64,
    plan_falls: i64,
    fumble: bool,
    rash: bool,
    late: i64,
    early: f64,
    queued: i64,
    window: i64,
    pause_until: i64,
    held: i64,
    backed_up: i64,
    backup_until: i64,
    grounded_for: i64,
    tile_piece: i64,
    tile_col: i64,
    tile_falls: i64,
    branch: i64,
    fork_at: i64,
    fork_falls: i64,
    pub aim: Aim,
    pub view: View,
    pub target: i64,
    pub seen_at: f64,
    pub react_at: f64,
    pub engaged_at: f64,
}

impl Runner {
    pub fn new(aim_key: i64) -> Self {
        Self {
            route: 0,
            wait: 0,
            runup: 0,
            mark: None,
            factor: 1.0,
            plan_index: -1,
            plan_falls: -1,
            fumble: false,
            rash: false,
            late: 0,
            early: 0.0,
            queued: 0,
            window: -1,
            pause_until: 0,
            held: 0,
            backed_up: -1,
            backup_until: 0,
            grounded_for: 0,
            tile_piece: -1,
            tile_col: -1,
            tile_falls: -1,
            branch: 0,
            fork_at: -1,
            fork_falls: -1,
            aim: Aim::new(aim_key),
            view: View {
                yaw: 0.0,
                pitch: 0.0,
            },
            target: 0,
            seen_at: f64::NEG_INFINITY,
            react_at: 0.0,
            engaged_at: 0.0,
        }
    }

    /// How this one differs from its preset, drawn once a round.
    pub fn draw(&mut self, draws: &Draws, skill: &Skill, round: i64, entity: i64) {
        let subject = round * 8192 + entity % 8192;
        let draw = Stream::new(mix(draws.skill ^ mix(subject)), 0).next_range_f(-1.0, 1.0);
        self.factor = (1.0 + skill.variety * clampf(draw, -1.0, 1.0)).max(0.05);
    }

    /// Back on the course after a fall, at `at`.
    pub fn fell(&mut self, route: &Route, at: Vec3, tick: i64, rate: i64, recover: f64) {
        self.put_at(route, at);
        if let Some(point) = route.point(self.route).filter(|p| p.branch != 0) {
            self.branch = point.branch;
        }
        self.pause_until = tick + (recover * self.factor * rate as f64) as i64;
        self.plan_index = -1;
        self.backed_up = -1;
        self.backup_until = 0;
    }

    /// The route goes on from `at`.
    pub fn put_at(&mut self, route: &Route, at: Vec3) {
        self.route = route.after(at, 0);
    }
}

pub(super) fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

pub(super) fn yaw_of(way: Vec3) -> f64 {
    rad_to_deg(f64::from(-way.x).atan2(f64::from(-way.z)))
}

fn heading(yaw: f64) -> Vec3 {
    let r = yaw.to_radians();
    Vec3::new(-r.sin() as f32, 0.0, -r.cos() as f32)
}

fn len(v: Vec3) -> f64 {
    f64::from(v.length())
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    f64::from(a.dot(b))
}

fn lifted(v: Vec3, by: f64) -> Vec3 {
    Vec3::new(v.x, (f64::from(v.y) + by) as f32, v.z)
}

/// The course and everybody on it, for one tick.
pub(super) struct Field<'a> {
    pub rules: Rules,
    pub skill: Skill,
    pub draws: Draws,
    pub route: &'a Route,
    pub deck: Option<&'a Deck>,
    pub hazards: Option<&'a Hazards>,
    /// Where an arm passes at jumping height, and how far it reaches.
    pub high: &'a [(Vec3, f64)],
    pub tick: i64,
    pub rate: i64,
    pub round: i64,
    pub bodies: &'a [Body],
}

/// One stand-in's turn: its own row and memory, and everybody else's.
struct Turn<'a> {
    f: &'a Field<'a>,
    b: &'a Body,
    index: usize,
    all: &'a [Runner],
    r: Runner,
    press: Press,
}

impl Field<'_> {
    /// What stand-in `index` presses this tick. `runners` is one per body, in the same order.
    pub fn run(&self, index: usize, runners: &mut [Runner], press: Press) -> Press {
        let r = std::mem::replace(&mut runners[index], Runner::new(0));
        let mut turn = Turn {
            f: self,
            b: &self.bodies[index],
            index,
            all: runners,
            r,
            press,
        };
        turn.go();
        let (r, press) = (turn.r, turn.press);
        runners[index] = r;
        press
    }

    fn rate(&self) -> f64 {
        self.rate as f64
    }

    fn supported(&self, at: Vec3, tick: i64) -> bool {
        self.deck.is_some_and(|d| d.supported(at, tick))
    }

    fn path_clear(&self, from: Vec3, to: Vec3, tick: i64, speed: f64, margin: f64) -> bool {
        self.hazards
            .is_none_or(|h| h.path_clear(from, to, tick, speed, margin))
    }

    fn pace(&self, start_delay: f64, slack: f64) -> Pace {
        Pace {
            approach: self.rules.run_speed * self.rules.walk_scale,
            tile: self.rules.run_speed,
            start_delay,
            slack,
            margin_seconds: self.rules.tile_margin,
        }
    }

    fn crossing_clear(&self, from: Vec3, to: Vec3, tick: i64, line: Vec3, pace: &Pace) -> bool {
        self.deck
            .is_some_and(|d| d.crossing_clear(from, to, tick, line, pace))
    }

    /// Whether the `span` points past `index` can be run through from `from`, a little early or late.
    fn span_clear(&self, from: Vec3, index: i64, span: i64) -> bool {
        let count = self.route.len() as i64;
        if span <= 1 {
            return self
                .route
                .point(index + 1)
                .is_none_or(|p| self.path_clear(from, p.at, self.tick, self.rules.run_speed, 0.5));
        }
        [-SPAN_SLACK, 0.0, SPAN_SLACK].into_iter().all(|slack| {
            let mut offset: f64 = slack;
            let mut here = from;
            for i in index + 1..(index + 1 + span).min(count) {
                let Some(there) = self.route.point(i).map(|p| p.at) else {
                    return true;
                };
                let hopping = self.route.point(i - 1).is_some_and(|p| p.jump);
                let speed = if hopping {
                    self.rules.hop_speed
                } else {
                    self.rules.run_speed
                };
                let begins = self.tick + (offset.max(0.0) * self.rate()) as i64;
                if !self.path_clear(here, there, begins, speed / 0.8, 0.0) {
                    return false;
                }
                offset += len(flat(there - here)) / speed;
                here = there;
            }
            true
        })
    }

    /// The flat speed a jump from `from` needs to land on `to`; infinite when it is out of reach.
    fn jump_speed_needed(&self, from: Vec3, to: Vec3) -> f64 {
        let g = self.rules.gravity;
        let up = (2.0 * g * self.rules.jump_height).sqrt();
        let root = up * up - 2.0 * g * f64::from(to.y - from.y);
        if root <= 0.0 {
            return f64::INFINITY;
        }
        let airtime = (up + root.sqrt()) / g;
        (len(flat(to - from)) - 0.2).max(0.0) / airtime.max(0.05)
    }

    /// The way the route runs at `at`.
    fn tile_line(&self, at: Vec3) -> Vec3 {
        let nearest = self.route.nearest(at);
        let before = self.route.prev(nearest, 0);
        match (self.route.point(nearest), self.route.point(before)) {
            (Some(n), Some(b)) => n.at - b.at,
            _ => Vec3::default(),
        }
    }
}

impl Turn<'_> {
    fn roll(&self, key: i64, salt: i64) -> f64 {
        let subject = (self.f.round * 4099 + self.b.entity % 4096) * 65536 + (salt & 0xffff);
        Stream::new(mix(key ^ mix(subject)), 0).next_range_f(0.0, 1.0)
    }

    fn others(&self) -> impl Iterator<Item = &Body> {
        let me = self.index;
        self.f
            .bodies
            .iter()
            .enumerate()
            .filter(move |(i, b)| *i != me && b.in_the_way())
            .map(|(_, b)| b)
    }

    fn velocity(&self) -> Vec3 {
        flat(self.b.velocity)
    }

    fn go(&mut self) {
        let f = self.f;
        if f.tick < self.r.pause_until {
            self.press.stop();
            return;
        }
        let count = f.route.len() as i64;
        let index = self.r.route.min(count - 1);
        let next_index = self.next_for(index);
        let Some(mut point) = f.route.point(index).copied() else {
            return;
        };
        let next = f.route.point(next_index).copied();
        let before = f
            .route
            .point(f.route.prev(index, self.r.branch))
            .map(|p| p.at);
        if self.fell_back(index, &point) {
            return;
        }
        let at = self.b.at;
        let grounded = self.b.grounded;
        let on_tile = grounded && self.b.ground.on_tile();
        let original = point.at;
        if point.board && !point.ride {
            point.at = point.at + self.tile_column(point.at, on_tile);
        }
        let toward = flat(point.at - at);
        self.plan(index, &point);
        self.press.face(toward);
        self.press.go(0.0, 1.0);
        let from = before.unwrap_or(at);
        if self.air(&point, toward, before, next_index) {
            return;
        }
        if point.board && grounded {
            match self.tile_wait(&point, original, from, on_tile) {
                Some(there) => point.at = there,
                None => return,
            }
        }
        if self.stops(&point, next.as_ref(), toward, on_tile) {
            return;
        }
        let running = self.press.moving();
        let mut hop_yaw = self.press.yaw;
        if let Some(n) = next.filter(|_| point.jump && point.reach > 0.6 && grounded) {
            if len(toward) < 1.5 {
                hop_yaw = yaw_of(n.at - at);
            }
        }
        self.hop(hop_yaw);
        if running && !self.press.moving() && point.jump {
            return;
        }
        if self.hop_is_jump(&point, next.is_some(), toward, next_index) {
            return;
        }
        self.reach(index, next_index, &point, next.as_ref(), toward, on_tile);
    }

    fn next_for(&mut self, index: i64) -> i64 {
        let route = self.f.route;
        if let Some(own) = route.point(index).map(|p| p.branch).filter(|b| *b != 0) {
            self.r.branch = own;
            return route.next(index, own);
        }
        let ways = route.branches(index);
        let Some(first) = ways.first() else {
            return route.next(index, 0);
        };
        if self.r.fork_at != index || self.r.fork_falls != self.b.falls {
            let roll = self.roll(self.f.draws.risk, index * 64 + self.b.falls);
            let risky = roll * 100.0 < self.f.skill.risk;
            let chosen = ways.iter().find(|w| w.risky == risky).unwrap_or(first);
            self.r.branch = chosen.branch;
            self.r.fork_at = index;
            self.r.fork_falls = self.b.falls;
        }
        route.next(index, self.r.branch)
    }

    /// Dropped to an earlier part of the course without a fall: the route goes back there.
    fn fell_back(&mut self, index: i64, point: &Point) -> bool {
        if (self.f.tick + self.b.entity) % 32 != 0
            || !self.b.grounded
            || point.at.y - self.b.at.y <= 2.0
        {
            return false;
        }
        let nearest = self.f.route.after(self.b.at, self.r.branch);
        if nearest >= index - 1 {
            return false;
        }
        self.r.route = nearest;
        true
    }

    /// What goes wrong at this point, drawn once per attempt at it.
    fn plan(&mut self, index: i64, point: &Point) {
        if self.r.plan_index == index && self.r.plan_falls == self.b.falls {
            return;
        }
        let (skill, draws, factor) = (self.f.skill, self.f.draws, self.r.factor);
        let salt = index * 64 + self.b.falls;
        self.r.plan_index = index;
        self.r.plan_falls = self.b.falls;
        self.r.fumble = self.roll(draws.fumble, salt) * 100.0 < skill.fumble * factor;
        self.r.rash = self.roll(draws.rash, salt) * 100.0 < skill.rash * factor;
        let mut off = (self.roll(draws.timing, salt) * 2.0 - 1.0) * skill.timing * factor;
        if point.reach > 0.6 {
            off *= 0.35;
        }
        self.r.late = (off.max(0.0) * self.f.rate()) as i64;
        self.r.queued = 0;
        self.r.early = (-off).max(0.0) * self.f.rules.run_speed;
        self.r.window = -1;
    }

    /// Whether somebody solid is on the top of `point`, or about to be.
    fn top_taken(&self, point: &Point) -> bool {
        if !(point.jump || point.bounce) || point.reach <= 0.6 {
            return false;
        }
        self.others().any(|o| {
            let gap = flat(point.at - o.at);
            let across = len(gap);
            (across < 1.5 && f64::from((o.at.y - point.at.y).abs()) < 2.5)
                || (!o.grounded && across < 5.0 && dot(flat(o.velocity), gap) > 0.0)
        })
    }

    /// How far aside the tile column this runner claimed lies.
    fn tile_column(&mut self, point: Vec3, on_tile: bool) -> Vec3 {
        let f = self.f;
        let Some((deck, cell)) = f.deck.and_then(|d| Some((d, d.tile_cell(point)?))) else {
            return Vec3::default();
        };
        let piece = cell.piece as i64;
        let ground = self.b.ground;
        if on_tile {
            if ground.piece == cell.piece {
                self.r.tile_piece = piece;
                self.r.tile_col = ground.sub % ground.cols;
                self.r.tile_falls = self.b.falls;
            }
        } else if self.r.tile_piece != piece || self.r.tile_falls != self.b.falls {
            let claims = self.tile_claims(cell.piece, point);
            let line = f.tile_line(point);
            let pace = f.pace(f.rules.tile_start, 1.0);
            let mut best: Option<(i64, i64, f64)> = None;
            for (col, claimed) in (0i64..).zip(claims) {
                if !deck.column_crossable(cell.piece, col, self.b.at, point, line, &pace) {
                    continue;
                }
                let aside = len(deck.tile_shift(cell.piece, self.b.at, col));
                if best.is_none_or(|(_, c, d)| claimed < c || (claimed == c && aside < d)) {
                    best = Some((col, claimed, aside));
                }
            }
            self.r.tile_piece = piece;
            self.r.tile_col = best.map_or(cell.col, |b| b.0);
            self.r.tile_falls = self.b.falls;
        }
        deck.tile_shift(cell.piece, point, self.r.tile_col)
    }

    /// How many other stand-ins claimed each column of the grid under `point`.
    fn tile_claims(&self, piece: usize, point: Vec3) -> Vec<i64> {
        let f = self.f;
        let Some(deck) = f.deck else {
            return Vec::new();
        };
        let mut claims = vec![0; deck.tile_columns(point).len()];
        for (i, (body, runner)) in f.bodies.iter().zip(self.all).enumerate() {
            if i == self.index
                || !body.bot
                || runner.tile_piece != piece as i64
                || runner.tile_falls != body.falls
            {
                continue;
            }
            let theirs = runner.route.min(f.route.len() as i64 - 1);
            let there = f.route.point(theirs).and_then(|p| deck.tile_cell(p.at));
            if there.is_none_or(|c| c.piece != piece) {
                continue;
            }
            if let Some(n) = usize::try_from(runner.tile_col)
                .ok()
                .and_then(|c| claims.get_mut(c))
            {
                *n += 1;
            }
        }
        claims
    }

    /// In the air, on a spring or on a ride: true when the tick is spent.
    fn air(&mut self, point: &Point, toward: Vec3, before: Option<Vec3>, next: i64) -> bool {
        let grounded = self.b.grounded;
        let line = point.at - before.unwrap_or(self.b.at);
        if !grounded {
            if point.jump || point.bounce || point.board {
                self.land_on(point.at, line, point.reach > 0.6);
            } else if before.is_some() && self.save_landing(point.at, line) {
                return true;
            }
        }
        let over_it = len(toward) < 2.5 && dot(toward, line) < 0.0;
        if point.bounce
            && (len(toward) < point.reach || over_it)
            && self.b.velocity.y > 0.0
            && !grounded
        {
            self.r.route = next;
            return true;
        }
        if point.ride && grounded && self.b.ground.carries {
            self.r.wait = 0;
            self.r.route = next;
            self.press.stop();
            return true;
        }
        false
    }

    /// Steers a jump onto `target`: full ahead until the landing would run past it.
    fn land_on(&mut self, target: Vec3, line: Vec3, top: bool) {
        let gap = flat(target - self.b.at);
        if len(gap) > 7.0 {
            return;
        }
        let g = self.f.rules.gravity;
        let vy = f64::from(self.b.velocity.y);
        let root = vy * vy - 2.0 * g * f64::from(target.y - self.b.at.y);
        if root < 0.0 {
            return;
        }
        let falls_in = (vy + root.sqrt()) / g;
        self.press.face(gap);
        let current = self.velocity();
        let mut along = flat(line);
        if len(along) < 0.5 {
            along = current;
        }
        let mut over = 0.0;
        if len(along) > 0.01 {
            let lands = self.b.at + current.scale(falls_in);
            over = dot(flat(lands - target), along.normalized());
        }
        over -= LAND_PAST;
        if over <= if top { 0.05 } else { 0.25 } || falls_in <= 0.02 || len(current) < 0.5 {
            self.press.stop();
            return;
        }
        self.press.face(current);
        let ticks_left = (falls_in * self.f.rate()).max(1.0);
        let per_tick = over / falls_in / ticks_left;
        let full = self.f.rules.run_speed * 30.0 / self.f.rate();
        let pull = clampf(per_tick / full * self.f.skill.landing, 0.02, 1.0);
        self.press.go(0.0, -pull);
    }

    /// Walked off an edge with only a gap ahead: pulls back onto what is still below.
    fn save_landing(&mut self, target: Vec3, line: Vec3) -> bool {
        let f = self.f;
        let current = self.velocity();
        let speed = len(current);
        if speed < 0.5 {
            return false;
        }
        let g = f.rules.gravity;
        let vy = f64::from(self.b.velocity.y);
        let root = vy * vy - 2.0 * g * f64::from(target.y - self.b.at.y);
        if root < 0.0 {
            return false;
        }
        let falls_in = (vy + root.sqrt()) / g;
        let below = lifted(Vec3::new(self.b.at.x, target.y, self.b.at.z), 0.1);
        let lands = below + current.scale(falls_in);
        let lands_tick = f.tick + (falls_in * f.rate()) as i64;
        if f.supported(lands, lands_tick) || !f.supported(below, f.tick) {
            return false;
        }
        let ahead = flat(line);
        if len(ahead) < 0.5
            || !f.supported(
                below + ahead.normalized().scale(speed * falls_in),
                lands_tick,
            )
        {
            return false;
        }
        self.press.face(current);
        self.press.go(0.0, -1.0);
        true
    }

    /// Waits for a tile crossing. Where the point is now, or None when the tick is spent waiting.
    fn tile_wait(
        &mut self,
        point: &Point,
        original: Vec3,
        before: Vec3,
        on_tile: bool,
    ) -> Option<Vec3> {
        let f = self.f;
        let at = self.b.at;
        let waited = self.r.wait;
        let line = point.at - before;
        let mut there = point.at;
        let from_deck = f
            .deck
            .filter(|_| !on_tile)
            .and_then(|d| Some((d, d.tile_cell(point.at)?)));
        let mut across = from_deck.map_or(Vec3::default(), |(d, cell)| {
            let col = if self.r.tile_col >= 0 {
                self.r.tile_col
            } else {
                cell.col
            };
            d.tile_shift(cell.piece, at, col)
        });
        let lined_up = len(across) <= TILE_LINED_UP;
        let mut may = lined_up && self.may_board(point.at, line, on_tile);
        if from_deck.is_some() && !may && lined_up && self.r.rash {
            may = f.supported(point.at, f.tick);
        }
        let limit = f.rate * if point.span <= 1 { 6 } else { 24 };
        if may || waited >= limit {
            return Some(there);
        }
        if let Some((deck, cell)) =
            from_deck.filter(|_| waited >= (TILE_PATIENCE * f.rate()) as i64)
        {
            let walk = f.rules.run_speed * f.rules.walk_scale;
            let claims = self.tile_claims(cell.piece, point.at);
            let own = self.r.tile_col;
            let owned = usize::try_from(own)
                .ok()
                .and_then(|c| claims.get(c))
                .copied();
            let crowded = waited >= (2.0 * TILE_PATIENCE * f.rate()) as i64;
            for (col, claimed) in (0i64..).zip(&claims) {
                if col == own || (!crowded && owned.is_some_and(|o| *claimed > o)) {
                    continue;
                }
                let step = deck.tile_shift(cell.piece, at, col);
                let delay = len(step) / walk + f.rules.tile_start;
                let later = f.tick + (delay * f.rate()) as i64;
                let landing = original + deck.tile_shift(cell.piece, original, col);
                let pace = f.pace(f.rules.tile_start, 1.0);
                if f.crossing_clear(at + step, landing, later, line, &pace) {
                    self.r.tile_col = col;
                    there = landing;
                    across = step;
                    break;
                }
            }
        }
        if self.ground_dropping() && f.supported(there, f.tick) {
            return Some(there);
        }
        self.r.wait = waited + 1;
        self.press.stop();
        if from_deck.is_some() {
            let forward = if len(line) > 0.05 {
                flat(line.normalized())
            } else {
                Vec3::default()
            };
            if !f.supported(lifted(at + forward.scale(1.3), 0.1), f.tick) {
                self.press.face(forward);
                self.press.go(0.0, -1.0);
                self.press.buttons |= WALK;
            } else if len(across) > 0.15 {
                self.press.face(across);
                self.press.go(0.0, 1.0);
                self.press.buttons |= WALK;
            }
        }
        None
    }

    fn ground_dropping(&self) -> bool {
        let ground = self.b.ground;
        self.b.grounded
            && ground.on_tile()
            && self
                .f
                .deck
                .is_some_and(|d| d.tile_dropping(ground.piece, ground.sub, self.f.tick))
    }

    /// Whether to set off now for the moving thing or the tiles at `to`.
    fn may_board(&self, to: Vec3, line: Vec3, on_tile: bool) -> bool {
        let f = self.f;
        let distance = len(flat(to - self.b.at));
        let tiles = f.deck.is_some_and(|d| d.tile_cell(to).is_some());
        if tiles {
            let moving = len(self.velocity()) > 1.0;
            let start = if moving { 0.0 } else { f.rules.tile_start };
            let slack = if on_tile { TILE_ON_SLACK } else { 1.0 };
            return f.crossing_clear(self.b.at, to, f.tick, line, &f.pace(start, slack));
        }
        if distance > 5.0 {
            return false;
        }
        let run = f.rules.run_speed.max(0.5);
        let lands = f.tick + (distance / run * f.rate()) as i64 + f.rate / 8;
        f.supported(to, lands) && f.supported(to, lands + f.rate / 4)
    }

    /// Slows for what comes, and queues behind a person about to jump.
    fn stops(&mut self, point: &Point, next: Option<&Point>, toward: Vec3, on_tile: bool) -> bool {
        let distance = len(toward);
        let stops = point.wait || (next.is_some_and(|n| n.board) && !on_tile);
        if point.walk || (stops && distance < 1.6 && distance > point.reach) {
            self.press.buttons |= WALK;
        }
        if point.board
            && !point.ride
            && !on_tile
            && self
                .f
                .deck
                .is_some_and(|d| !d.tile_columns(point.at).is_empty())
        {
            self.press.buttons |= WALK;
        }
        if point.jump && distance < 4.0 && self.r.queued < self.f.rate * 2 && self.queue(point.at) {
            self.r.queued += 1;
            return true;
        }
        false
    }

    /// Stops behind a person who is ahead, slow and nearer the jump.
    fn queue(&mut self, jump_at: Vec3) -> bool {
        if !self.b.grounded || !self.press.moving() {
            return false;
        }
        let heading = self.press.heading();
        let mine = len(flat(jump_at - self.b.at));
        let blocked = self.others().any(|o| {
            let gap = o.at - self.b.at;
            if f64::from(gap.y.abs()) > 0.8 {
                return false;
            }
            let gap = flat(gap);
            let ahead = dot(gap, heading);
            let going = dot(o.velocity, heading);
            ahead > 0.0
                && ahead < 1.5
                && len(gap - heading.scale(ahead)) < 0.9
                && going > -0.5
                && going < 3.0
                && len(flat(jump_at - o.at)) < mine
        });
        if blocked {
            self.press.stop();
        }
        blocked
    }

    /// Ducks or jumps what the obstacles bring, unless this one misses it.
    fn hop(&mut self, yaw: f64) {
        let f = self.f;
        let Some(hazards) = f.hazards else {
            return;
        };
        if !self.b.grounded || !self.press.moving() {
            return;
        }
        let run = Run {
            at: self.b.at,
            heading: heading(yaw),
            speed: f.rules.run_speed,
            tick: f.tick,
            rate: f.rate,
            limits: Vec3::new(1.0, 1.0, 1.0),
        };
        let near = f
            .high
            .iter()
            .any(|(hub, reach)| len(flat(self.b.at - *hub)) <= reach + 3.0);
        let asked = hazards.hop(&run, near);
        let (duck, jump) = (asked & 1 != 0, asked & 2 != 0);
        if !duck && !jump {
            return;
        }
        let bucket = f.tick / (f.rate / 2).max(1);
        if self.roll(f.draws.hop, bucket) * 100.0 < f.skill.hop_miss * self.r.factor {
            return;
        }
        if jump && !duck && hazards.wait(&run) {
            self.press.stop();
            self.press.buttons &= !WALK;
            return;
        }
        self.press.buttons |= if duck { CROUCH } else { JUMP };
    }

    /// A hop that already lands beyond the edge's gap is the jump.
    fn hop_is_jump(&mut self, point: &Point, has_next: bool, toward: Vec3, next: i64) -> bool {
        let f = self.f;
        if !self.b.grounded
            || self.press.buttons & JUMP == 0
            || !point.jump
            || point.reach > 0.6
            || !has_next
        {
            return false;
        }
        let g = f.rules.gravity;
        let airtime = 2.0 * (2.0 * g * f.rules.jump_height).sqrt() / g;
        let velocity = self.velocity();
        let lands = lifted(self.b.at + velocity.scale(airtime), 0.1);
        if len(velocity) * airtime > len(toward)
            && f.supported(lands, f.tick + (airtime * f.rate()) as i64)
        {
            self.r.route = next;
            return true;
        }
        false
    }

    /// The last metres to a point: waits, run-ups, takeoffs, and on to the next.
    fn reach(
        &mut self,
        index: i64,
        next_index: i64,
        point: &Point,
        next: Option<&Point>,
        toward: Vec3,
        on_tile: bool,
    ) {
        let f = self.f;
        let grounded = self.b.grounded;
        let distance = len(toward);
        self.unstick();
        if point.board && grounded {
            self.board_edge(point.at, on_tile);
        }
        let line = next.map_or(Vec3::default(), |n| flat(n.at - point.at));
        if f.tick < self.r.backup_until && grounded {
            if len(line) > 0.01 {
                self.press.face(line);
            }
            self.press.go(0.0, -1.0);
            return;
        }
        let mut reach = point.reach + if point.jump { self.r.early } else { 0.0 };
        if point.jump
            && point.reach > 0.6
            && grounded
            && len(line) > 0.01
            && -dot(toward, line.normalized()) > 0.0
            && distance < 2.2
        {
            reach = reach.max(distance + 0.01);
        }
        if point.jump {
            let taken = point.reach <= 0.6
                && grounded
                && distance < 3.0
                && next.is_some_and(|n| self.top_taken(n));
            if !taken {
                self.r.held = 0;
            } else if self.r.held < f.rate * 2 {
                self.r.held += 1;
                self.press.go(0.0, if distance < 2.0 { -0.7 } else { 0.0 });
                return;
            }
        }
        if distance > reach {
            return;
        }
        if point.wait && next.is_some() && !self.r.rash && self.window_holds(index, point.span) {
            return;
        }
        self.r.wait = 0;
        if point.board && !grounded {
            return;
        }
        if point.jump && !self.takeoff(index, point, next, toward) {
            return;
        }
        self.r.route = next_index;
    }

    /// Jumps now and then when it has run on one spot for a second.
    fn unstick(&mut self) {
        let f = self.f;
        if self
            .r
            .mark
            .is_some_and(|m| m.release >= 0 && f.tick < m.release)
        {
            self.press.stop();
            return;
        }
        if self.r.mark.is_some_and(|m| f.tick - m.tick < f.rate) {
            return;
        }
        let stuck = self.r.mark.is_some_and(|m| {
            self.press.moving()
                && f.tick - m.tick < f.rate * 3 / 2
                && len(flat(self.b.at - m.at)) < 0.4
        });
        let mut release = -1;
        if stuck {
            if self.b.grounded {
                self.press.buttons |= JUMP;
            } else {
                release = f.tick + f.rate / 2;
            }
        }
        self.r.mark = Some(Mark {
            at: self.b.at,
            tick: f.tick,
            release,
        });
    }

    /// Stops at, or jumps, the edge of what it stands on when nothing is ahead.
    fn board_edge(&mut self, point: Vec3, on_tile: bool) {
        let f = self.f;
        let heading = self.press.heading();
        let is_tile = |p: Vec3| f.deck.is_some_and(|d| d.tile_cell(p).is_some());
        let lead = if !on_tile && is_tile(point) {
            0.35
        } else {
            0.7
        };
        let ahead = lifted(self.b.at + heading.scale(lead), 0.1);
        if on_tile && is_tile(ahead) {
            if !f.supported(ahead, f.tick) && !self.ground_dropping() {
                self.press.stop();
            }
        } else if !f.supported(ahead, f.tick)
            && !f.supported(lifted(self.b.at + heading.scale(1.6), 0.1), f.tick)
        {
            self.press.buttons |= JUMP;
        }
    }

    /// Stands until the way ahead is clear, then for as long as it takes to notice.
    fn window_holds(&mut self, index: i64, span: i64) -> bool {
        let f = self.f;
        let limit = f.rate * if span <= 1 { 6 } else { 24 };
        if self.r.window < 0 {
            if self.r.wait < limit && !f.span_clear(self.b.at, index, span) {
                self.r.wait += 1;
                self.stand();
                return true;
            }
            self.r.window = f.tick;
        }
        let react = (f.skill.reaction * self.r.factor * f.rate()) as i64;
        if f.tick - self.r.window < react {
            self.stand();
            return true;
        }
        false
    }

    fn stand(&mut self) {
        self.press.stop();
        self.press.buttons &= !JUMP;
    }

    /// At the edge of a jump. True once the runner has left, or fumbled it.
    fn takeoff(&mut self, index: i64, point: &Point, next: Option<&Point>, toward: Vec3) -> bool {
        let f = self.f;
        if !self.b.grounded {
            self.r.grounded_for = 0;
            return false;
        }
        self.r.grounded_for += 1;
        if self.r.grounded_for < 2 && point.reach > 0.6 {
            return false;
        }
        self.takeoff_aim(point, next, toward);
        if self.runup(point, next, toward) {
            return false;
        }
        let velocity = self.velocity();
        let speed = len(velocity);
        let mut squint = 0.0;
        if let Some(n) = next.filter(|_| speed > 0.5) {
            let line = flat(n.at - point.at);
            if len(line) > 0.01 {
                squint = rad_to_deg(f64::from(velocity.angle_to(line)));
            }
        }
        if (speed < f.rules.run_speed * 0.6 || squint > 30.0)
            && point.reach <= 0.6
            && self.r.backed_up != index
            && !self.b.ground.turntable
        {
            self.r.backed_up = index;
            self.r.backup_until = f.tick + (0.4 * f.rate()) as i64;
        }
        if f.tick < self.r.backup_until {
            self.press.go(0.0, -1.0);
            return false;
        }
        if self.r.late > 0 {
            self.r.late -= 1;
            return false;
        }
        if !self.r.fumble {
            self.press.buttons |= JUMP;
        }
        true
    }

    /// Faces the jump, and brakes for one it would overshoot.
    fn takeoff_aim(&mut self, point: &Point, next: Option<&Point>, toward: Vec3) {
        let Some(next) = next else {
            return;
        };
        let f = self.f;
        let velocity = self.velocity();
        let facing = flat(next.at - self.b.at);
        let far = len(facing) > 0.1;
        if point.reach > 0.6 {
            let ahead = if far {
                facing.normalized()
            } else {
                Vec3::default()
            };
            let beyond = -dot(toward, ahead);
            let going = dot(velocity, ahead);
            let need = f.jump_speed_needed(self.b.at, next.at);
            if far && (beyond < 0.2 || going >= need) {
                self.press.face(facing);
            }
            let spare = going - need * TAKEOFF_SPARE;
            if spare >= 0.0 && far && dot(self.b.ground.carry, facing) >= 0.0 {
                self.press
                    .go(0.0, -clampf(spare / f.rules.ground_brake, 0.0, 1.0));
            }
        } else {
            let line = flat(next.at - point.at);
            if len(line) > 0.1 && dot(toward, line) < 0.0 && dot(velocity, line) > 0.0 {
                self.press.face(line);
            }
        }
        if point.onward && far {
            self.press.face(facing);
        }
    }

    /// Runs on for a few ticks to have the speed the jump needs.
    fn runup(&mut self, point: &Point, next: Option<&Point>, toward: Vec3) -> bool {
        let f = self.f;
        let spent = self.r.runup;
        let velocity = self.velocity();
        let speed = len(velocity);
        if let Some(next) = next.filter(|_| point.reach > 0.6) {
            let line = flat(next.at - point.at);
            let past = if len(line) > 0.01 {
                -dot(toward, line.normalized())
            } else {
                0.0
            };
            let needed = f.jump_speed_needed(self.b.at, next.at);
            let gap = flat(next.at - self.b.at);
            let (mut closing, mut across) = (speed, 0.0);
            if len(gap) > 0.01 {
                let ahead = gap.normalized();
                closing = dot(velocity, ahead);
                across = len(velocity - ahead.scale(closing));
            }
            if (closing < needed * 1.05 || across > 1.5)
                && past < point.reach + 0.6
                && spent < RUNUP_TICKS * 3
            {
                self.r.runup = spent + 1;
                if len(gap) > 0.1 {
                    self.press.face(gap);
                }
                return true;
            }
        } else if speed < f.rules.run_speed * 0.85 && spent < RUNUP_TICKS / 3 {
            self.r.runup = spent + 1;
            return true;
        }
        self.r.runup = 0;
        false
    }
}
