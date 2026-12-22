//! GSBotStyle's phases (gs-bot `gs_bot_style.gd`): hiding, peeking back, moving to an angle and
//! holding it, and the style's own legs in a fight. The script is the specification: its
//! arithmetic, its order of draws on the bot's style stream. The mind holds the state; the
//! caller walks the legs and turns the view a [`Lead`] or [`After`] asks for.

use crate::memory::{Memory, NOWHERE};
use crate::num::{Stream, Vec2, Vec3, clampf, deg_to_rad, lerpf};
use crate::places::{P, cover_near, vantage};

/// Nearer than this a cover is blown (GSBotStyle.CLOSE).
const CLOSE: f64 = 5.0;
const ARRIVE: f64 = 1.3;
const TRAVEL_MAX: f64 = 12.0;

/// GSBotStyle's phase numbers.
pub mod phase {
    pub const NONE: i64 = 0;
    pub const HIDE: i64 = 1;
    pub const RETURN: i64 = 2;
    pub const MOVE: i64 = 3;
    pub const HOLD: i64 = 4;
}

/// What the intent's state becomes; the script holds the names.
pub mod state {
    pub const COVER: i64 = 1;
    pub const PEEK: i64 = 2;
    pub const SNEAK: i64 = 3;
    pub const REPOSITION: i64 = 4;
    pub const VANTAGE: i64 = 5;
    pub const RUSH: i64 = 6;
}

/// A row's span: `[lo, hi]` drawn evenly, or a constant (`hi` NaN) that draws nothing.
pub type Span = (f64, f64);

/// How a style's row fights.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fight {
    #[default]
    Duel,
    Peek,
    Rush,
}

/// The style row in play, as far as the phases read it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    pub fight: Fight,
    pub camp: bool,
    pub peek: Span,
    pub hide: Span,
    pub patience: Span,
    pub reposition: f64,
    pub sneak: f64,
    pub flank: f64,
    pub cover_reload: f64,
    pub crouch: f64,
}

impl Row {
    pub const LEN: usize = 13;

    pub fn from_row(a: &[f64]) -> Option<Self> {
        if a.len() != Self::LEN {
            return None;
        }
        Some(Self {
            fight: match a[0] as i64 {
                1 => Fight::Peek,
                2 => Fight::Rush,
                _ => Fight::Duel,
            },
            camp: a[1] != 0.0,
            peek: (a[2], a[3]),
            hide: (a[4], a[5]),
            patience: (a[6], a[7]),
            reposition: a[8],
            sneak: a[9],
            flank: a[10],
            cover_reload: a[11],
            crouch: a[12],
        })
    }
}

/// One bot's style state, the script's fields of the same names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub phase: i64,
    pub until: f64,
    pub since: f64,
    pub spot: Vec3,
    pub peek_spot: Vec3,
    pub threat: Vec3,
    pub face: Vec3,
    pub exposed_since: f64,
    pub shots: i64,
    pub peek_len: f64,
    pub flank: f64,
    pub reload_hide: bool,
    pub killed: bool,
    pub sneak: bool,
    pub hold_crouch: bool,
    pub vantage_next: f64,
    pub j_patience: f64,
    pub j_peek: f64,
    /// A bit per phase begun since the caller last took them.
    pub begun: i64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            phase: phase::NONE,
            until: f64::NEG_INFINITY,
            since: f64::NEG_INFINITY,
            spot: NOWHERE,
            peek_spot: NOWHERE,
            threat: NOWHERE,
            face: NOWHERE,
            exposed_since: f64::NEG_INFINITY,
            shots: 0,
            peek_len: 1.5,
            flank: 0.0,
            reload_hide: false,
            killed: false,
            sneak: false,
            hold_crouch: false,
            vantage_next: f64::NEG_INFINITY,
            j_patience: 1.0,
            j_peek: 1.0,
            begun: 0,
        }
    }
}

/// Where a leading phase turns the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// Nowhere new.
    Keep,
    At(Vec3),
    /// Level, the way the legs go.
    Along,
    /// Turn on the spot, 15 degrees a second.
    Drift,
}

/// What a bot with nothing in sight does ([`Style::lead`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    /// No phase has this tick.
    No,
    /// Look for a vantage away from here ([`Style::to_vantage`]), and lead again if one is found.
    Vantage(Vec3),
    Go {
        to: Vec3,
        quiet: bool,
        look: Look,
        state: i64,
    },
    Stand {
        look: Look,
        state: i64,
    },
}

/// The style's legs over the fight's ([`Style::after_fight`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum After {
    Keep,
    /// On to the cover it is making for.
    Go(Vec3),
    /// Take cover now ([`Style::hide`]).
    Hide,
    Rush(Vec2),
}

/// [`Style::after_fight`]'s inputs.
#[derive(Clone, Copy, Debug)]
pub struct Fought {
    pub here: Vec3,
    pub threat: Vec3,
    pub now: f64,
    pub fired: bool,
    pub retreating: bool,
    /// The magazine's fill, negative when unknown.
    pub magazine: f64,
}

fn p(v: Vec3) -> P {
    [v.x, v.y, v.z]
}

fn v(p: P) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn raised(at: Vec3, up: f32) -> Vec3 {
    at + Vec3::new(0.0, up, 0.0)
}

fn at(here: Vec3, there: Vec3) -> bool {
    there == NOWHERE || (Vec2::new(there.x - here.x, there.z - here.z).length() as f64) < ARRIVE
}

fn between(span: Span, rng: &mut Stream) -> f64 {
    if span.1.is_nan() {
        return span.0;
    }
    lerpf(span.0, span.1, rng.next_unit())
}

/// `Vector3.rotated(Vector3.UP, by)`, the engine's basis in `f32`.
fn turned(d: Vec3, by: f64) -> Vec3 {
    let by = by as f32;
    let (s, c) = (by.sin(), by.cos());
    Vec3::new(c * d.x + s * d.z, d.y, -s * d.x + c * d.z)
}

impl Style {
    pub const LEN: usize = 26;

    pub fn to_row(&self) -> [f64; Self::LEN] {
        let f = |b: bool| if b { 1.0 } else { 0.0 };
        let mut a = [0.0; Self::LEN];
        a[0] = self.phase as f64;
        a[1] = self.until;
        a[2] = self.since;
        for (i, w) in [self.spot, self.peek_spot, self.threat, self.face]
            .into_iter()
            .enumerate()
        {
            a[3 + i * 3] = w.x as f64;
            a[4 + i * 3] = w.y as f64;
            a[5 + i * 3] = w.z as f64;
        }
        a[15] = self.exposed_since;
        a[16] = self.shots as f64;
        a[17] = self.peek_len;
        a[18] = self.flank;
        a[19] = f(self.reload_hide);
        a[20] = f(self.killed);
        a[21] = f(self.sneak);
        a[22] = f(self.hold_crouch);
        a[23] = self.vantage_next;
        a[24] = self.j_patience;
        a[25] = self.j_peek;
        a
    }

    pub fn from_row(a: &[f64]) -> Option<Self> {
        if a.len() != Self::LEN {
            return None;
        }
        let w = |i: usize| Vec3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32);
        Some(Self {
            phase: a[0] as i64,
            until: a[1],
            since: a[2],
            spot: w(3),
            peek_spot: w(6),
            threat: w(9),
            face: w(12),
            exposed_since: a[15],
            shots: a[16] as i64,
            peek_len: a[17],
            flank: a[18],
            reload_hide: a[19] != 0.0,
            killed: a[20] != 0.0,
            sneak: a[21] != 0.0,
            hold_crouch: a[22] != 0.0,
            vantage_next: a[23],
            j_patience: a[24],
            j_peek: a[25],
            begun: 0,
        })
    }

    fn begin(&mut self, next: i64, now: f64, until: f64) {
        self.phase = next;
        self.since = now;
        self.until = until;
        self.begun |= 1 << next;
    }

    fn end(&mut self) {
        self.phase = phase::NONE;
        self.until = f64::NEG_INFINITY;
        self.spot = NOWHERE;
        self.killed = false;
    }

    /// `engage`: which side to flank, whether to reload in cover, how long to peek.
    pub fn engage(&mut self, r: &Row, rng: &mut Stream) {
        self.exposed_since = f64::NEG_INFINITY;
        self.shots = 0;
        self.flank = 0.0;
        if rng.next_unit() < r.flank {
            self.flank = if rng.next_unit() < 0.5 { 1.0 } else { -1.0 };
        }
        self.reload_hide = rng.next_unit() < r.cover_reload;
        self.peek_len = between(r.peek, rng) * self.j_peek;
    }

    pub fn after_fight(&mut self, r: &Row, f: &Fought) -> After {
        let flat = Vec2::new(f.threat.x - f.here.x, f.threat.z - f.here.z);
        let dist = flat.length() as f64;
        if self.phase == phase::HIDE {
            if dist < CLOSE || at(f.here, self.spot) || f.now > self.since + TRAVEL_MAX {
                self.end();
            } else {
                return After::Go(self.spot);
            }
        } else if self.phase != phase::NONE {
            self.end();
        }
        if self.exposed_since == f64::NEG_INFINITY {
            self.exposed_since = f.now;
        }
        if f.fired {
            self.shots += 1;
        }
        let exposed = f.now - self.exposed_since;
        if dist > CLOSE && !f.retreating {
            if self.reload_hide && f.magazine >= 0.0 && f.magazine < 0.2 {
                self.reload_hide = false;
                return After::Hide;
            }
            if r.fight == Fight::Peek
                && exposed >= self.peek_len
                && (self.shots > 0 || exposed >= self.peek_len * 2.0)
            {
                return After::Hide;
            }
        }
        if r.fight == Fight::Rush && dist > 3.5 && !f.retreating {
            let dir = flat.div_scalar(dist);
            let side = Vec2::new(-dir.y, dir.x)
                .scale(self.flank)
                .scale(0.8)
                .scale(clampf((dist - 3.5) / 6.0, 0.0, 1.0));
            return After::Rush((dir + side).normalized());
        }
        After::Keep
    }

    /// `_hide` up to its legs, which go to [`Style::spot`]: `walk` and `sees` as in
    /// [`cover_near`], `cover_crouch` the profile's.
    #[allow(clippy::too_many_arguments)]
    pub fn hide(
        &mut self,
        r: &Row,
        here: Vec3,
        threat: Vec3,
        now: f64,
        cover_crouch: f64,
        rng: &mut Stream,
        snaps: bool,
        walk: impl FnMut(P) -> P,
        sees: impl FnMut(P) -> bool,
    ) {
        let cover = cover_near(p(here), p(threat), rng, snaps, walk, sees);
        self.peek_spot = here;
        self.threat = threat;
        self.spot = v(cover);
        self.hold_crouch = rng.next_unit() < cover_crouch;
        let until = now + between(r.hide, rng) * self.j_peek;
        self.begin(phase::HIDE, now, until);
    }

    /// `_to_vantage`: whether a phase was begun.
    #[allow(clippy::too_many_arguments)]
    pub fn to_vantage(
        &mut self,
        r: &Row,
        here: Vec3,
        away_from: Vec3,
        points: &[P],
        now: f64,
        rng: &mut Stream,
        sees: impl FnMut(P, P) -> bool,
    ) -> bool {
        let Some((spot, face)) = vantage(p(here), p(away_from), points, rng, sees) else {
            self.end();
            return false;
        };
        self.spot = v(spot);
        self.face = v(face);
        self.sneak = rng.next_unit() < r.sneak;
        self.hold_crouch = rng.next_unit() < r.crouch + 0.3;
        self.killed = false;
        let d = self.spot - here;
        let far = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt() as f64;
        self.begin(phase::MOVE, now, now + TRAVEL_MAX + far * 0.3);
        true
    }

    /// `lead`, up to its legs and look. `free` is false while an objective or a pickup has the
    /// bot; `id` is the brain's.
    #[allow(clippy::too_many_arguments)]
    pub fn lead(
        &mut self,
        r: &Row,
        m: &Memory,
        here: Vec3,
        eye: Vec3,
        now: f64,
        free: bool,
        id: i64,
        rng: &mut Stream,
    ) -> Lead {
        self.exposed_since = f64::NEG_INFINITY;
        self.shots = 0;
        let never = f64::NEG_INFINITY;
        // The script calls itself again when a phase begins another.
        loop {
            match self.phase {
                phase::HIDE => {
                    let there = at(here, self.spot);
                    if now >= self.until && (there || now > self.since + TRAVEL_MAX) {
                        if self.killed || rng.next_unit() < r.reposition {
                            return Lead::Vantage(self.peek_spot);
                        }
                        self.begin(phase::RETURN, now, now + TRAVEL_MAX);
                        self.spot = self.peek_spot;
                        continue;
                    }
                    let (look, state) = (self.pre_aim(), state::COVER);
                    if there {
                        return Lead::Stand { look, state };
                    }
                    let (to, quiet) = (self.spot, false);
                    return Lead::Go {
                        to,
                        quiet,
                        look,
                        state,
                    };
                }
                phase::RETURN => {
                    if at(here, self.spot) || now >= self.until {
                        if r.camp && free {
                            self.hold(r, now, rng);
                            self.face = self.threat;
                            continue;
                        }
                        self.end();
                        return Lead::No;
                    }
                    return Lead::Go {
                        to: self.spot,
                        quiet: true,
                        look: self.pre_aim(),
                        state: state::PEEK,
                    };
                }
                phase::MOVE => {
                    if !free {
                        self.end();
                        return Lead::No;
                    }
                    if at(here, self.spot) {
                        self.hold(r, now, rng);
                        continue;
                    }
                    if now >= self.until {
                        self.end();
                        return Lead::No;
                    }
                    return Lead::Go {
                        to: self.spot,
                        quiet: self.sneak,
                        look: Look::Along,
                        state: if self.sneak {
                            state::SNEAK
                        } else {
                            state::REPOSITION
                        },
                    };
                }
                phase::HOLD => {
                    let burnt = m.hurt_at > self.since;
                    if !free || burnt || now >= self.until {
                        self.end();
                        return if free && r.camp {
                            Lead::Vantage(here)
                        } else {
                            Lead::No
                        };
                    }
                    let mut look = self.face;
                    if m.heard_at > self.since && m.heard_pos != NOWHERE {
                        look = m.heard_pos;
                    }
                    let state = state::VANTAGE;
                    if look == NOWHERE {
                        let look = Look::Drift;
                        return Lead::Stand { look, state };
                    }
                    let sweep = 18.0 * (now * 0.4 + (id % 83) as f64).sin();
                    let dir = turned(raised(look, 1.25) - eye, deg_to_rad(sweep));
                    let look = Look::At(eye + dir);
                    return Lead::Stand { look, state };
                }
                _ => {
                    if self.killed {
                        self.killed = false;
                        if free
                            && (r.fight == Fight::Peek || r.camp)
                            && rng.next_unit() < r.reposition
                        {
                            return Lead::Vantage(here);
                        }
                    }
                    if free
                        && r.camp
                        && now >= self.vantage_next
                        && m.last_seen_pos == NOWHERE
                        && m.heard_at == never
                        && m.hurt_at == never
                    {
                        self.vantage_next = now + 3.0;
                        return Lead::Vantage(here);
                    }
                    return Lead::No;
                }
            }
        }
    }

    fn hold(&mut self, r: &Row, now: f64, rng: &mut Stream) {
        let until = now + between(r.patience, rng) * self.j_patience;
        self.begin(phase::HOLD, now, until);
    }

    /// The view on where the threat will come out.
    fn pre_aim(&self) -> Look {
        if self.threat == NOWHERE {
            return Look::Keep;
        }
        Look::At(raised(self.threat, 1.25))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: [f64; Row::LEN] = [
        1.0,
        1.0,
        1.0,
        2.0,
        0.5,
        f64::NAN,
        4.0,
        8.0,
        0.0,
        1.0,
        1.0,
        1.0,
        0.2,
    ];

    fn at_x(x: f32) -> Vec3 {
        Vec3::new(x, 0.0, 0.0)
    }

    fn fought(now: f64, x: f32) -> Fought {
        Fought {
            here: at_x(x),
            threat: at_x(20.0),
            now,
            fired: true,
            retreating: false,
            magazine: 1.0,
        }
    }

    #[test]
    fn the_state_survives_a_row() {
        let mut s = Style {
            phase: phase::MOVE,
            spot: Vec3::new(1.5, -2.0, 3.0),
            shots: 4,
            killed: true,
            ..Style::default()
        };
        s.begun = 0;
        assert_eq!(Style::from_row(&s.to_row()), Some(s));
        assert_eq!(Style::from_row(&[0.0]), None);
    }

    #[test]
    fn a_peeker_hides_comes_back_and_holds() {
        let r = Row::from_row(&ROW).unwrap();
        let m = Memory::default();
        let mut rng = Stream::new(9, 0);
        let mut s = Style::default();
        s.engage(&r, &mut rng);
        // Two for the flank (always), one for the reload, one for the peek.
        assert_eq!(rng.counter, 4);
        assert!(s.flank != 0.0 && s.reload_hide);
        assert_eq!(s.after_fight(&r, &fought(1.0, 0.0)), After::Keep);
        assert_eq!(s.after_fight(&r, &fought(3.5, 0.0)), After::Hide);
        let sees = |_| false;
        s.hide(
            &r,
            at_x(0.0),
            at_x(20.0),
            3.5,
            1.0,
            &mut rng,
            false,
            |p| p,
            sees,
        );
        // The flip and the crouch; the constant hide draws nothing.
        assert_eq!(rng.counter, 6);
        assert_eq!(s.phase, phase::HIDE);
        assert_eq!(s.after_fight(&r, &fought(3.6, 0.0)), After::Go(s.spot));

        let cover = s.spot;
        let eye = raised(cover, 1.6);
        let lead = |s: &mut Style, here, now, free, rng: &mut Stream| {
            s.lead(&r, &m, here, eye, now, free, 7, rng)
        };
        let look = Look::At(Vec3::new(20.0, 1.25, 0.0));
        let state = state::COVER;
        assert_eq!(
            lead(&mut s, cover, 3.7, true, &mut rng),
            Lead::Stand { look, state }
        );
        // Out of its time in cover: back to where it peeked from, quietly.
        let got = lead(&mut s, cover, 4.1, true, &mut rng);
        assert!(matches!(got, Lead::Go { quiet: true, to, .. } if to == at_x(0.0)));
        assert_eq!(rng.counter, 7);
        // There: a camper holds the angle, watching the threat's.
        let got = lead(&mut s, at_x(0.0), 5.0, true, &mut rng);
        assert!(matches!(
            got,
            Lead::Stand {
                state: state::VANTAGE,
                ..
            }
        ));
        assert_eq!(s.phase, phase::HOLD);
        assert_eq!(s.begun, 0b10110);
        // Called away: the phase ends.
        assert_eq!(lead(&mut s, at_x(0.0), 5.1, false, &mut rng), Lead::No);
        assert_eq!(s.phase, phase::NONE);
    }

    #[test]
    fn an_idle_camper_asks_for_a_vantage_every_three_seconds() {
        let r = Row::from_row(&ROW).unwrap();
        let mut m = Memory::default();
        let mut rng = Stream::new(1, 0);
        let mut s = Style::default();
        let here = at_x(0.0);
        let mut ask =
            |s: &mut Style, m: &Memory, now| s.lead(&r, m, here, here, now, true, 1, &mut rng);
        assert_eq!(ask(&mut s, &m, 1.0), Lead::Vantage(here));
        assert_eq!(ask(&mut s, &m, 2.0), Lead::No);
        assert_eq!(ask(&mut s, &m, 4.0), Lead::Vantage(here));
        m.hurt_at = 5.0;
        assert_eq!(ask(&mut s, &m, 9.0), Lead::No);
        assert!(!s.to_vantage(&r, here, here, &[], 9.0, &mut rng, |_, _| true));
    }

    #[test]
    fn a_rush_closes_in_and_stops_close_by() {
        let r = Row {
            fight: Fight::Rush,
            ..Row::default()
        };
        let mut s = Style::default();
        assert_eq!(
            s.after_fight(&r, &fought(1.0, 0.0)),
            After::Rush(Vec2::new(1.0, 0.0))
        );
        assert_eq!(s.after_fight(&r, &fought(1.0, 17.0)), After::Keep);
    }
}
