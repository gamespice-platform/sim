//! `GSBotGoal.plan`: a bot's job in a flag or hill mode, decided and drawn as the script does it.

use crate::memory::NOWHERE;
use crate::num::{Stream, Vec2, Vec3, clampf, lerp3, maxf, scale3};

const KEEP: f64 = 3.0;
const ARRIVED: f64 = 2.0;
const ARRIVED_HEIGHT: f64 = 1.5;
const NEAR_FLAG: f64 = 22.0;
const TAKE_RANGE: f64 = 20.0;
const TAKE_CLOSE: f64 = 6.0;
const SUPPORT_AT: f64 = 0.35;
const INTERCEPT_RANGE: f64 = 40.0;
const CLEAR_SEC: f64 = 1.5;
const STANDOFF: f64 = 7.0;
/// `GSBotMuster.STAGE_AT`, and `GSBotObjective.cap_scale`'s constants.
const STAGE_AT: f64 = 0.3;
const CAP_RANGE: f64 = 60.0;
const CAP_STEP: f64 = 15.0;
const CAP_SCALE_MAX: f64 = 6.0;

/// `GSBotObjective`'s flag states.
const HOME: i32 = 0;
const CARRIED: i32 = 1;
const DROPPED: i32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Roam,
    Defend,
    Attack,
    Support,
}

impl Role {
    pub fn of(n: i64) -> Self {
        match n {
            1 => Self::Defend,
            2 => Self::Attack,
            3 => Self::Support,
            _ => Self::Roam,
        }
    }
}

/// `GSBotGoal.kind`, in the order the bridge numbers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Return,
    Capture,
    Grab,
    Intercept,
    Escort,
    Hold,
    Defend,
}

impl Kind {
    pub fn of(n: i64) -> Self {
        match n {
            1 => Self::Return,
            2 => Self::Capture,
            3 => Self::Grab,
            4 => Self::Intercept,
            5 => Self::Escort,
            6 => Self::Hold,
            7 => Self::Defend,
            _ => Self::None,
        }
    }
}

/// `GSBotObjective`'s flag rows, indexed by team number.
#[derive(Clone, Copy)]
pub struct Flags<'a> {
    pub known: &'a [u8],
    pub home: &'a [Vec3],
    pub flag: &'a [Vec3],
    pub capture: &'a [Vec3],
    pub state: &'a [i32],
    pub carrier: &'a [i64],
}

impl Flags<'_> {
    /// Whether every row is as long as `known`.
    pub fn whole(&self) -> bool {
        let n = self.known.len();
        [
            self.home.len(),
            self.flag.len(),
            self.capture.len(),
            self.state.len(),
            self.carrier.len(),
        ]
        .iter()
        .all(|&l| l == n)
    }

    fn row(&self, team: i64) -> Option<usize> {
        let t = usize::try_from(team).ok()?;
        (self.known.get(t) == Some(&1)).then_some(t)
    }

    fn home_of(&self, team: i64) -> Vec3 {
        self.row(team).map_or(NOWHERE, |t| self.home[t])
    }

    fn flag_at(&self, team: i64) -> Vec3 {
        self.row(team).map_or(NOWHERE, |t| self.flag[t])
    }

    fn state_of(&self, team: i64) -> i32 {
        self.row(team).map_or(HOME, |t| self.state[t])
    }

    fn capture_for(&self, team: i64) -> Vec3 {
        let Some(t) = self.row(team) else {
            return NOWHERE;
        };
        if self.capture[t] != NOWHERE {
            self.capture[t]
        } else {
            self.home[t]
        }
    }

    fn carrying(&self, id: i64) -> bool {
        (0..self.known.len())
            .any(|t| self.known[t] == 1 && self.state[t] == CARRIED && self.carrier[t] == id)
    }

    /// The nearest other team with a flag; -1 for none.
    fn enemy_of(&self, team: i64, from: Vec3) -> i64 {
        let mut best = -1;
        let mut best_d = f32::INFINITY;
        for t in 0..self.known.len() {
            if t as i64 == team || self.known[t] != 1 {
                continue;
            }
            let d = (self.flag[t] - from).length_squared();
            if d < best_d {
                best_d = d;
                best = t as i64;
            }
        }
        best
    }

    fn cap_scale(&self) -> f64 {
        if self.row(1).is_none() || self.row(2).is_none() {
            return 1.0;
        }
        let apart = self.home[1].distance_to(self.home[2]) as f64;
        clampf(1.0 + (apart - CAP_RANGE) / CAP_STEP, 1.0, CAP_SCALE_MAX)
    }

    /// `GSBotMuster.stage_of` when `at` has yet to pass it.
    fn stage_ahead(&self, team: i64, at: Vec3) -> Option<Vec3> {
        if self.row(team).is_none() || self.cap_scale() <= 1.0 {
            return None;
        }
        let home = self.home_of(team);
        let enemy = self.enemy_of(team, home);
        if enemy < 0 {
            return None;
        }
        let foe = self.home_of(enemy);
        let stage = lerp3(home, foe, STAGE_AT);
        (stage != NOWHERE && flat(at, foe) > flat(stage, foe)).then_some(stage)
    }
}

fn flat(a: Vec3, b: Vec3) -> f32 {
    Vec2::new(a.x - b.x, a.z - b.z).length()
}

/// The two things a plan asks the world.
pub trait Ground {
    /// How many waypoints there are; asked once per spot.
    fn count(&mut self) -> usize;
    /// Waypoint `i` of the last count.
    fn point(&self, i: usize) -> Vec3;
    /// The walkable point nearest `at`; [`NOWHERE`] for none, or with no world.
    fn walkable(&mut self, at: Vec3) -> Vec3;
}

/// The hill, when the mode has one.
#[derive(Clone, Copy)]
pub struct Hill {
    pub at: Vec3,
    pub radius: f64,
    pub owner: i64,
}

/// Who plans, and with what.
#[derive(Clone, Copy)]
pub struct In {
    pub id: i64,
    pub team: i64,
    pub role: Role,
    pub pos: Vec3,
    pub now: f64,
    pub threat_at: f64,
    pub defend_radius: f64,
    pub focus: f64,
    /// Whether this team's wave has yet to go (`not muster.ready(team)`).
    pub musters: bool,
    pub hill: Option<Hill>,
}

/// `GSBotGoal`'s fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub kind: Kind,
    pub dest: Vec3,
    pub urgent: bool,
    pub anchor: Vec3,
    pub leash: f64,
    pub face: Vec3,
    pub free_until: f64,
    pub hold_until: f64,
}

impl Default for Goal {
    fn default() -> Self {
        Self {
            kind: Kind::None,
            dest: NOWHERE,
            urgent: false,
            anchor: NOWHERE,
            leash: f64::INFINITY,
            face: NOWHERE,
            free_until: f64::NEG_INFINITY,
            hold_until: f64::NEG_INFINITY,
        }
    }
}

impl Goal {
    /// `GSBotGoal.plan` with an active objective.
    pub fn plan(&mut self, me: &In, o: &Flags, world: &mut impl Ground, rng: &mut Stream) {
        if let Some(hill) = me.hill {
            self.plan_point(me, hill, world, rng);
            return;
        }
        let enemy = o.enemy_of(me.team, me.pos);
        if o.carrying(me.id) {
            let loose = if o.state_of(me.team) == DROPPED {
                o.flag_at(me.team)
            } else {
                NOWHERE
            };
            if loose != NOWHERE && near(me.pos, loose, NEAR_FLAG) {
                self.aim(Kind::Return, loose, true);
            } else {
                self.aim(Kind::Capture, o.capture_for(me.team), true);
            }
            return;
        }
        if takes_flag(me, o, enemy) {
            let spot = take_spot(me, o, world, enemy);
            self.aim(Kind::Grab, spot, true);
            return;
        }
        self.urgent = false;
        if self.recover(me, o, enemy) || self.strays_off(me, rng) {
            return;
        }
        let escort = teammate_carrier(o, enemy, me.id);
        match me.role {
            Role::Attack => {
                if escort != NOWHERE {
                    self.aim(Kind::Escort, escort, false);
                } else if enemy >= 0 {
                    if !self.muster(me, o, enemy, world, rng) {
                        self.aim(Kind::Grab, o.flag_at(enemy), false);
                    }
                } else {
                    self.clear();
                }
            }
            Role::Support => {
                if escort != NOWHERE {
                    self.aim(Kind::Escort, escort, false);
                } else if enemy >= 0 && o.row(me.team).is_some() {
                    if self.moves_on(Kind::Hold, me) {
                        let mid = lerp3(o.home_of(me.team), o.home_of(enemy), SUPPORT_AT);
                        self.take_post(
                            Kind::Hold,
                            mid,
                            me.defend_radius,
                            (3.0, 4.0),
                            me,
                            world,
                            rng,
                        );
                    }
                    self.face = o.home_of(enemy);
                } else {
                    self.clear();
                }
            }
            Role::Defend => {
                let home = o.home_of(me.team);
                if home == NOWHERE {
                    self.clear();
                    return;
                }
                if self.moves_on(Kind::Defend, me) {
                    self.take_post(
                        Kind::Defend,
                        home,
                        me.defend_radius,
                        (2.0, 4.0),
                        me,
                        world,
                        rng,
                    );
                }
                self.anchor = home;
                self.leash = 2.0 * me.defend_radius;
                self.face = if enemy >= 0 {
                    o.home_of(enemy)
                } else {
                    NOWHERE
                };
            }
            Role::Roam => {}
        }
    }

    fn plan_point(&mut self, me: &In, hill: Hill, world: &mut impl Ground, rng: &mut Stream) {
        self.urgent = false;
        if self.strays_off(me, rng) {
            return;
        }
        let r = hill.radius;
        match me.role {
            Role::Defend => {
                if self.moves_on(Kind::Defend, me) {
                    self.take_post(Kind::Defend, hill.at, r * 0.7, (2.0, 4.0), me, world, rng);
                }
                self.anchor = hill.at;
                self.leash = maxf(2.0 * r, me.defend_radius);
            }
            Role::Attack => {
                if hill.owner == me.team {
                    self.clear();
                } else if self.moves_on(Kind::Grab, me) {
                    self.take_post(Kind::Grab, hill.at, r * 0.5, (2.0, 2.0), me, world, rng);
                }
            }
            Role::Support => {
                if self.moves_on(Kind::Hold, me) {
                    self.take_post(Kind::Hold, hill.at, r * 1.6, (3.0, 4.0), me, world, rng);
                }
                self.face = hill.at;
            }
            Role::Roam => {}
        }
    }

    /// Off the job: no role, in a free spell, or one begins now.
    fn strays_off(&mut self, me: &In, rng: &mut Stream) -> bool {
        if me.now < self.free_until || me.role == Role::Roam {
            self.clear();
            return true;
        }
        if me.role != Role::Attack && rng.next_unit() < (1.0 - me.focus) * 0.15 {
            self.free_until = me.now + 4.0 + 4.0 * rng.next_unit();
            self.clear();
            return true;
        }
        false
    }

    fn arrived(&self, at: Vec3) -> bool {
        self.dest != NOWHERE
            && (at.y as f64 - self.dest.y as f64).abs() < ARRIVED_HEIGHT
            && (Vec2::of(
                at.x as f64 - self.dest.x as f64,
                at.z as f64 - self.dest.z as f64,
            )
            .length() as f64)
                < ARRIVED
    }

    /// Whether a post of `kind` is to be picked: none yet, or this one was held long enough.
    fn moves_on(&self, kind: Kind, me: &In) -> bool {
        self.kind != kind || (self.arrived(me.pos) && me.now >= self.hold_until)
    }

    /// Heads for a spot near `centre` and holds there `hold.0` to `hold.0 + hold.1` seconds.
    #[allow(clippy::too_many_arguments)]
    fn take_post(
        &mut self,
        kind: Kind,
        centre: Vec3,
        radius: f64,
        hold: (f64, f64),
        me: &In,
        world: &mut impl Ground,
        rng: &mut Stream,
    ) {
        let spot = spot_near(world, centre, radius, rng);
        self.aim(kind, spot, false);
        self.hold_until = me.now + hold.0 + hold.1 * rng.next_unit();
    }

    fn aim(&mut self, kind: Kind, at: Vec3, urgent: bool) {
        if kind != self.kind
            || self.dest == NOWHERE
            || at == NOWHERE
            || at.distance_to(self.dest) as f64 > KEEP
        {
            self.dest = at;
        }
        self.kind = kind;
        self.urgent = urgent;
        self.anchor = NOWHERE;
        self.leash = f64::INFINITY;
        self.face = NOWHERE;
    }

    pub fn clear(&mut self) {
        *self = Self {
            free_until: self.free_until,
            hold_until: self.hold_until,
            ..Self::default()
        };
    }

    fn recover(&mut self, me: &In, o: &Flags, enemy: i64) -> bool {
        let own = o.state_of(me.team);
        let own_at = o.flag_at(me.team);
        let close = |m: f64| own_at != NOWHERE && near(me.pos, own_at, m);
        let near_own = close(NEAR_FLAG);
        let carrier = teammate_carrier(o, enemy, me.id);
        let waiting = carrier != NOWHERE && near(carrier, o.capture_for(me.team), NEAR_FLAG);
        let reach = own == DROPPED || close(INTERCEPT_RANGE);
        let attacks = me.role == Role::Attack;
        let mut recovers = !attacks || near_own || waiting || (carrier == NOWHERE && reach);
        let standoff = waiting && own == CARRIED;
        if standoff && me.role == Role::Defend && !near_own && !reach {
            recovers = false;
        }
        if own == HOME || !recovers || me.role == Role::Roam {
            return false;
        }
        let kind = if own == DROPPED {
            Kind::Return
        } else {
            Kind::Intercept
        };
        self.aim(kind, own_at, standoff && attacks);
        true
    }

    fn muster(
        &mut self,
        me: &In,
        o: &Flags,
        enemy: i64,
        world: &mut impl Ground,
        rng: &mut Stream,
    ) -> bool {
        if !me.musters {
            return false;
        }
        let Some(stage) = o.stage_ahead(me.team, me.pos) else {
            return false;
        };
        if self.kind != Kind::Hold || self.dest == NOWHERE {
            let spot = spot_near(world, stage, me.defend_radius, rng);
            self.aim(Kind::Hold, spot, false);
        }
        self.face = o.home_of(enemy);
        true
    }
}

fn near(a: Vec3, b: Vec3, m: f64) -> bool {
    (a.distance_to(b) as f64) < m
}

fn takes_flag(me: &In, o: &Flags, enemy: i64) -> bool {
    if enemy < 0 || me.role == Role::Roam || o.state_of(enemy) == CARRIED {
        return false;
    }
    let at = o.flag_at(enemy);
    let range = if o.state_of(me.team) != HOME {
        TAKE_CLOSE
    } else {
        TAKE_RANGE
    };
    at != NOWHERE && near(me.pos, at, range)
}

fn take_spot(me: &In, o: &Flags, world: &mut impl Ground, enemy: i64) -> Vec3 {
    let at = o.flag_at(enemy);
    if o.state_of(enemy) != HOME || me.now - me.threat_at >= CLEAR_SEC {
        return at;
    }
    let from = |p: Vec3| Vec3::new(p.x - at.x, 0.0, p.z - at.z);
    let mut away = from(me.pos);
    if (away.length() as f64) < 0.5 {
        away = from(o.home_of(me.team));
    }
    if (away.length() as f64) < 0.5 {
        return at;
    }
    let spot = at + scale3(away.normalized(), STANDOFF);
    let walk = world.walkable(spot);
    if walk != NOWHERE && near(walk, spot, 3.0) {
        walk
    } else {
        spot
    }
}

fn teammate_carrier(o: &Flags, enemy: i64, me: i64) -> Vec3 {
    match o.row(enemy) {
        Some(t) if o.state[t] == CARRIED && o.carrier[t] != me => o.flag[t],
        _ => NOWHERE,
    }
}

/// `GSBotGoal._spot_near`.
fn spot_near(world: &mut impl Ground, centre: Vec3, radius: f64, rng: &mut Stream) -> Vec3 {
    let n = world.count();
    if n > 0 {
        for _ in 0..5 {
            let point = world.point(rng.next_range_i(0, n as i64 - 1) as usize);
            if point.distance_to(centre) as f64 <= radius {
                return point;
            }
        }
    }
    let angle = rng.next_unit() * std::f64::consts::TAU;
    let out = Vec3::new(angle.cos() as f32, 0.0, angle.sin() as f32);
    let at = centre + scale3(scale3(out, radius), 0.3 + 0.5 * rng.next_unit());
    let walk = world.walkable(at);
    if walk != NOWHERE { walk } else { at }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bare;
    impl Ground for Bare {
        fn count(&mut self) -> usize {
            0
        }
        fn point(&self, _: usize) -> Vec3 {
            NOWHERE
        }
        fn walkable(&mut self, _: Vec3) -> Vec3 {
            NOWHERE
        }
    }

    struct Field {
        state: [i32; 3],
        carrier: [i64; 3],
        flag: [Vec3; 3],
    }

    const HOMES: [Vec3; 3] = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(-50.0, 0.0, 0.0),
        Vec3::new(50.0, 0.0, 0.0),
    ];

    impl Field {
        fn new() -> Self {
            Self {
                state: [0; 3],
                carrier: [-1; 3],
                flag: HOMES,
            }
        }
        fn flags(&self) -> Flags<'_> {
            Flags {
                known: &[0, 1, 1],
                home: &HOMES,
                flag: &self.flag,
                capture: &[NOWHERE; 3],
                state: &self.state,
                carrier: &self.carrier,
            }
        }
    }

    fn me(role: Role, x: f32) -> In {
        In {
            id: 7,
            team: 1,
            role,
            pos: Vec3::new(x, 0.0, 0.0),
            now: 100.0,
            threat_at: f64::NEG_INFINITY,
            defend_radius: 12.0,
            focus: 1.0,
            musters: false,
            hill: None,
        }
    }

    fn plan(i: In, f: &Field) -> (Goal, Stream) {
        let (mut g, mut rng) = (Goal::default(), Stream::new(3, 0));
        g.plan(&i, &f.flags(), &mut Bare, &mut rng);
        (g, rng)
    }

    #[test]
    fn a_carrier_runs_home_and_first_returns_a_loose_flag_close_by() {
        let mut f = Field::new();
        (f.state[2], f.carrier[2]) = (CARRIED, 7);
        let (g, rng) = plan(me(Role::Attack, 0.0), &f);
        assert_eq!((g.kind, g.dest, g.urgent), (Kind::Capture, HOMES[1], true));
        assert_eq!(rng.counter, 0);
        (f.state[1], f.flag[1]) = (DROPPED, Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(plan(me(Role::Attack, 0.0), &f).0.kind, Kind::Return);
    }

    #[test]
    fn an_attacker_grabs_and_stands_off_a_contested_stand() {
        let f = Field::new();
        let (g, rng) = plan(me(Role::Attack, 0.0), &f);
        assert_eq!((g.kind, g.dest, g.urgent), (Kind::Grab, HOMES[2], false));
        assert_eq!(rng.counter, 0);
        let mut close = me(Role::Attack, 40.0);
        assert_eq!(plan(close, &f).0.dest, HOMES[2]);
        close.threat_at = 99.0;
        let g = plan(close, &f).0;
        assert_eq!((g.dest, g.urgent), (Vec3::new(43.0, 0.0, 0.0), true));
    }

    #[test]
    fn an_attacker_waits_at_the_stage_until_its_wave_goes() {
        let f = Field::new();
        let mut i = me(Role::Attack, -50.0);
        i.musters = true;
        let g = plan(i, &f).0;
        assert_eq!((g.kind, g.face), (Kind::Hold, HOMES[2]));
        assert!(g.dest.distance_to(Vec3::new(-20.0, 0.0, 0.0)) <= 12.0);
        i.pos.x = 0.0;
        assert_eq!(plan(i, &f).0.kind, Kind::Grab);
    }

    #[test]
    fn a_defender_draws_its_focus_a_ring_spot_and_its_hold() {
        let (g, rng) = plan(me(Role::Defend, 0.0), &Field::new());
        assert_eq!((g.kind, g.anchor, g.leash), (Kind::Defend, HOMES[1], 24.0));
        assert_eq!(rng.counter, 4);
        assert!((102.0..106.0).contains(&g.hold_until));
        // Unfocused, it wanders now and then.
        let mut i = me(Role::Defend, 0.0);
        i.focus = -9.0;
        let (g, rng) = plan(i, &Field::new());
        assert_eq!((g.kind, rng.counter), (Kind::None, 2));
        assert!(g.free_until >= 104.0);
    }

    #[test]
    fn the_own_flag_is_recovered_by_role_and_reach() {
        let mut f = Field::new();
        (f.state[1], f.carrier[1], f.flag[1]) = (CARRIED, 9, Vec3::new(20.0, 0.0, 0.0));
        assert_eq!(plan(me(Role::Defend, -50.0), &f).0.kind, Kind::Intercept);
        assert_eq!(plan(me(Role::Attack, -50.0), &f).0.kind, Kind::Grab);
        assert_eq!(plan(me(Role::Attack, 0.0), &f).0.kind, Kind::Intercept);
    }

    #[test]
    fn an_attacker_leaves_its_own_hill() {
        let mut i = me(Role::Attack, 0.0);
        i.hill = Some(Hill {
            at: Vec3::new(5.0, 0.0, 5.0),
            radius: 6.0,
            owner: 2,
        });
        assert_eq!(plan(i, &Field::new()).0.kind, Kind::Grab);
        i.hill = i.hill.map(|h| Hill { owner: 1, ..h });
        assert_eq!(plan(i, &Field::new()).0.kind, Kind::None);
    }
}
