//! Smoke off gun barrels, for every shooter a client draws: each barrel's heat, the wisps a hot one gives off until it
//! has cooled, the puff a big shot leaves, and the drift of them all. Drawing only. There is no script version.

use gs_sim_math::Vec3;

/// Floats per quad in a 3D MultiMesh buffer with colours.
pub const STRIDE: usize = 16;

/// Under this much heat a barrel has stopped smoking, as a share of the heat it starts at.
const STOPS_AT: f64 = 0.3;
/// Wisps a second off a barrel at full heat, before its gun's own amount.
const WISPS: f64 = 16.0;
/// Seconds after a shot the wisps are held thin: the blast blows them off, and the aim stays clear.
const BLOWN: f64 = 0.16;
const BLOWN_SHARE: f64 = 0.4;
/// Seconds without a shot after which a cold barrel is forgotten.
const FORGET: f64 = 1.0;
/// How fast a puff takes on the air's speed, a second.
const DRAG: f32 = 3.2;
/// The share of the wind that reaches smoke by a gun: a body stands beside it.
const WIND_SHARE: f32 = 0.35;
/// Metres a second hot smoke climbs.
const RISE: f32 = 0.24;
const WOBBLE: f32 = 0.09;
/// The world's puffs are larger than the view model's, which are a hand's width from the eye.
const WORLD_SIZE: f32 = 1.7;
/// Strongest a wisp and a shot's puff are drawn, 0 to 1, before the smoke material's own alpha (0.7 in the FC pack).
const WISP_ALPHA: f32 = 0.6;
const PUFF_ALPHA: f32 = 0.85;
/// The share of that left on everybody else's smoke, which is larger and must not hide them.
const WORLD_ALPHA: f32 = 0.6;
/// The view model's puff is thrown this much slower: at full speed it is on the line of sight, and thinned, in a few frames.
const VIEW_THROW: f32 = 0.45;
/// How much of the view model's own smoke is left on the line of sight, and the angles (radians) it thins between.
const AIM_LEFT: f32 = 0.12;
const AIM_NEAR: f32 = 0.03;
const AIM_FAR: f32 = 0.1;
/// Metres from the eye smoke thins between, so nobody walks through a sheet.
const EYE_NEAR: f32 = 0.18;
const EYE_FAR: f32 = 0.5;
/// Heat a barrel starts glowing at.
const GLOWS_AT: f64 = 0.6;
/// The glow's strongest alpha (it is drawn added to the frame).
const GLOW_ALPHA: f32 = 0.85;
const GLOW_COLOUR: [f32; 3] = [1.0, 0.2, 0.03];
/// Metres of barrel behind the muzzle that glow, how wide it is drawn, and how far it sits off the barrel's axis
/// towards the eye so the barrel itself does not hide it.
const GLOW_LONG: f32 = 0.2;
const GLOW_WIDE: f32 = 0.05;
const GLOW_PROUD: f32 = 0.022;

/// One gun's figures. Heat runs from 0, cold, to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gun {
    /// Heat a shot adds.
    pub heat: f64,
    /// Heat lost a second.
    pub cooling: f64,
    /// Heat the barrel starts smoking at.
    pub smokes_at: f64,
    /// How thick its smoke is; 1 is a rifle's, 0 none.
    pub smoke: f64,
    /// The puff each shot leaves whatever the heat; 1 is a shotgun's, 0 none.
    pub puff: f64,
}

/// Where the smoke is seen from.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub pos: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    /// Out of the screen, towards the viewer.
    pub back: Vec3,
}

/// What a client chose.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Multiplier on all of it; 0 draws none.
    pub amount: f64,
    /// Most quads alive, the oldest going first; 0 for no limit.
    pub limit: usize,
}

#[derive(Clone, Copy, Debug)]
struct Barrel {
    key: i64,
    gun: Gun,
    view: bool,
    size: f32,
    heat: f64,
    smoking: bool,
    since_shot: f64,
    owed: f64,
}

#[derive(Clone, Copy, Debug)]
struct Puff {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    from: f32,
    to: f32,
    alpha: f32,
    turn: f32,
    spin: f32,
    phase: f32,
    view: bool,
}

/// A shot, as [`Barrels::fired`] takes it.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    /// Which gun model it left.
    pub key: i64,
    pub muzzle: Vec3,
    /// Down the barrel, unit.
    pub forward: Vec3,
    /// Drawn on the view model's layer.
    pub view: bool,
    /// Multiplier on the size, 1 for life size.
    pub size: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Barrels {
    barrels: Vec<Barrel>,
    puffs: Vec<Puff>,
    seed: u32,
}

impl Barrels {
    /// A shot from `gun`: heats its barrel and leaves the gun's puff.
    pub fn fired(&mut self, shot: Shot, gun: Gun, set: Settings) {
        let at = match self.barrels.iter().position(|b| b.key == shot.key) {
            Some(at) => at,
            None => {
                self.barrels.push(Barrel {
                    key: shot.key,
                    gun,
                    view: shot.view,
                    size: shot.size,
                    heat: 0.0,
                    smoking: false,
                    since_shot: 0.0,
                    owed: 0.0,
                });
                self.barrels.len() - 1
            }
        };
        let b = &mut self.barrels[at];
        if b.gun != gun {
            // The same model node now holds another gun, which is cold.
            (b.gun, b.heat, b.smoking) = (gun, 0.0, false);
        }
        (b.view, b.size, b.since_shot) = (shot.view, shot.size, 0.0);
        b.heat = (b.heat + gun.heat).min(1.0);
        b.smoking |= b.heat >= gun.smokes_at;
        self.puff(shot, gun.puff * set.amount);
    }

    /// Only the puff of a shot, `puff` strong.
    pub fn puff(&mut self, shot: Shot, puff: f64) {
        if puff <= 0.0 {
            return;
        }
        let big = puff as f32;
        let count = (puff * 6.0).ceil().clamp(1.0, 12.0) as usize;
        for i in 0..count {
            let along = (i as f32 + self.random()) / count as f32;
            let spread = self.scatter();
            let throw = if shot.view { VIEW_THROW } else { 1.0 };
            let speed = (0.5 + 2.2 * along) * big.sqrt().min(1.5) * throw;
            let size = shot.size * if shot.view { 1.0 } else { WORLD_SIZE } * big.sqrt();
            let (life, turn, spin, phase) = self.turns(0.75, 0.5);
            self.puffs.push(Puff {
                pos: shot.muzzle + shot.forward.times(0.03 + 0.1 * along) + spread.times(0.012),
                vel: shot.forward.times(speed) + spread.times(0.28),
                age: 0.0,
                life,
                from: 0.05 * size,
                to: 0.32 * size,
                alpha: PUFF_ALPHA * big.min(1.0),
                turn,
                spin,
                phase,
                view: shot.view,
            });
        }
    }

    /// `delta` seconds on in `wind` (m/s). `pose` gives where a barrel's muzzle is now and which way it looks, or `None`
    /// while its gun is not drawn. Returns how many quads and warm barrels are left.
    pub fn step(
        &mut self,
        delta: f64,
        wind: Vec3,
        set: Settings,
        mut pose: impl FnMut(i64) -> Option<(Vec3, Vec3)>,
    ) -> usize {
        let dt = delta as f32;
        let air = wind.times(WIND_SHARE);
        let settle = 1.0 - (-DRAG * dt).exp();
        self.puffs.retain_mut(|p| {
            p.age += dt;
            if p.age >= p.life {
                return false;
            }
            let wave = p.phase + p.age * 4.0;
            let want = air + Vec3::new(wave.sin() * WOBBLE, RISE, (wave * 0.8).cos() * WOBBLE);
            p.vel = p.vel + (want - p.vel).times(settle);
            p.pos = p.pos + p.vel.times(dt);
            p.turn += p.spin * dt;
            true
        });
        let mut barrels = std::mem::take(&mut self.barrels);
        for b in &mut barrels {
            b.since_shot += delta;
            b.heat = (b.heat - b.gun.cooling * delta).max(0.0);
            let stop = b.gun.smokes_at * STOPS_AT;
            b.smoking &= b.heat > stop;
            let amount = b.gun.smoke * set.amount;
            if !b.smoking || amount <= 0.0 {
                b.owed = 0.0;
                continue;
            }
            let hot = ((b.heat - stop) / (1.0 - stop).max(0.01))
                .clamp(0.0, 1.0)
                .sqrt();
            let blown = if b.since_shot < BLOWN {
                BLOWN_SHARE
            } else {
                1.0
            };
            b.owed += WISPS * hot * amount.sqrt() * blown * delta;
            if b.owed < 1.0 {
                continue;
            }
            // A long frame owes no more than a frame's worth of smoke in one spot.
            let count = b.owed.min(4.0) as usize;
            b.owed = b.owed.fract();
            let Some((muzzle, forward)) = pose(b.key) else {
                continue;
            };
            for _ in 0..count {
                self.wisp(b, muzzle, forward, (hot * amount.sqrt()) as f32);
            }
        }
        barrels.retain(|b| b.heat > 0.0 || b.since_shot < FORGET);
        self.barrels = barrels;
        if set.limit > 0 && self.puffs.len() > set.limit {
            self.puffs.drain(..self.puffs.len() - set.limit);
        }
        self.puffs.len() + self.barrels.len()
    }

    fn wisp(&mut self, b: &Barrel, muzzle: Vec3, forward: Vec3, thick: f32) {
        let spread = self.scatter();
        let size = b.size * if b.view { 1.0 } else { WORLD_SIZE };
        let (life, turn, spin, phase) = self.turns(1.2, 0.8);
        self.puffs.push(Puff {
            pos: muzzle + forward.times(0.01) + spread.times(0.004),
            vel: forward.times(0.16) + spread.times(0.05),
            age: 0.0,
            life,
            from: 0.022 * size,
            to: 0.2 * size,
            alpha: WISP_ALPHA * thick.min(1.5),
            turn,
            spin,
            phase,
            view: b.view,
        });
    }

    /// Fills `out` with the MultiMesh rows of the view model's smoke or the world's, turned to `eye`.
    pub fn draw(&self, view: bool, eye: &Eye, out: &mut Vec<f32>) {
        out.clear();
        for p in self.puffs.iter().filter(|p| p.view == view) {
            let t = p.age / p.life;
            let to = p.pos - eye.pos;
            let far = to.length();
            let mut alpha = p.alpha * (t * 9.0).min(1.0) * (1.0 - t).powf(1.4);
            alpha *= smooth(EYE_NEAR, EYE_FAR, far);
            if !view {
                alpha *= WORLD_ALPHA;
            } else if far > 0.0 {
                let ahead = (-to.dot(eye.back) / far).clamp(-1.0, 1.0);
                alpha *= AIM_LEFT + (1.0 - AIM_LEFT) * smooth(AIM_NEAR, AIM_FAR, ahead.acos());
            }
            let size = p.from + (p.to - p.from) * t.sqrt();
            let (s, c) = p.turn.sin_cos();
            let x = (eye.right.times(c) + eye.up.times(s)).times(size);
            let y = (eye.up.times(c) - eye.right.times(s)).times(size);
            let z = eye.back.times(size);
            out.extend_from_slice(&[
                x.x, y.x, z.x, p.pos.x, x.y, y.y, z.y, p.pos.y, x.z, y.z, z.z, p.pos.z, 1.0, 1.0,
                1.0, alpha,
            ]);
        }
    }

    /// Fills `out` with the MultiMesh rows of the red-hot barrels on the view model's layer, or in the world: one quad
    /// along each barrel behind its muzzle, turned to `eye`. `pose` as in [`Barrels::step`].
    pub fn glow(
        &self,
        view: bool,
        eye: &Eye,
        mut pose: impl FnMut(i64) -> Option<(Vec3, Vec3)>,
        out: &mut Vec<f32>,
    ) {
        out.clear();
        for b in self.barrels.iter().filter(|b| b.view == view) {
            let hot = ((b.heat - GLOWS_AT) / (1.0 - GLOWS_AT)).clamp(0.0, 1.0) as f32;
            if hot <= 0.0 {
                continue;
            }
            let Some((muzzle, forward)) = pose(b.key) else {
                continue;
            };
            let size = b.size * if view { 1.0 } else { WORLD_SIZE };
            let mid = muzzle - forward.times(GLOW_LONG * 0.5 * size);
            let to = eye.pos - mid;
            let far = to.length();
            if far <= 0.0 {
                continue;
            }
            let near = to.times(1.0 / far);
            let side = forward.cross(near);
            let across = side.length();
            let side = if across > 1e-3 {
                side.times(1.0 / across)
            } else {
                eye.up
            };
            let at = mid + near.times(GLOW_PROUD * size);
            let x = forward.times(GLOW_LONG * size);
            let y = side.times(GLOW_WIDE * size);
            let z = near.times(size);
            let [r, g, bl] = GLOW_COLOUR;
            out.extend_from_slice(&[
                x.x,
                y.x,
                z.x,
                at.x,
                x.y,
                y.y,
                z.y,
                at.y,
                x.z,
                y.z,
                z.z,
                at.z,
                r,
                g,
                bl,
                GLOW_ALPHA * hot * hot.sqrt(),
            ]);
        }
    }

    /// The heat of the barrel `key`, and whether it smokes. For a suite.
    pub fn heat(&self, key: i64) -> Option<(f64, bool)> {
        let b = self.barrels.iter().find(|b| b.key == key)?;
        Some((b.heat, b.smoking))
    }

    /// Quads alive on the view model's layer, or the world's.
    pub fn count(&self, view: bool) -> usize {
        self.puffs.iter().filter(|p| p.view == view).count()
    }

    pub fn clear(&mut self) {
        self.barrels.clear();
        self.puffs.clear();
    }

    /// 0 to 1.
    fn random(&mut self) -> f32 {
        // xorshift32, off zero.
        let mut x = if self.seed == 0 {
            0x9E37_79B9
        } else {
            self.seed
        };
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / 16_777_216.0
    }

    fn scatter(&mut self) -> Vec3 {
        Vec3::new(
            self.random() * 2.0 - 1.0,
            self.random() * 2.0 - 1.0,
            self.random() * 2.0 - 1.0,
        )
    }

    /// A life from `least` to `least + more` seconds, a turn, a spin and a phase.
    fn turns(&mut self, least: f32, more: f32) -> (f32, f32, f32, f32) {
        let tau = std::f32::consts::TAU;
        (
            least + more * self.random(),
            tau * self.random(),
            self.random() * 1.6 - 0.8,
            tau * self.random(),
        )
    }
}

fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LMG: Gun = Gun {
        heat: 0.03,
        cooling: 0.1,
        smokes_at: 0.4,
        smoke: 1.4,
        puff: 0.0,
    };
    const ALL: Settings = Settings {
        amount: 1.0,
        limit: 0,
    };

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn shot(view: bool) -> Shot {
        Shot {
            key: 7,
            muzzle: v(0.0, 0.0, 0.0),
            forward: v(0.0, 0.0, -1.0),
            view,
            size: 1.0,
        }
    }

    fn at_rest(_: i64) -> Option<(Vec3, Vec3)> {
        Some((v(0.0, 0.0, 0.0), v(0.0, 0.0, -1.0)))
    }

    /// `shots` at ten a second.
    fn burst(b: &mut Barrels, gun: Gun, shots: usize) {
        for _ in 0..shots {
            b.fired(shot(true), gun, ALL);
            for _ in 0..6 {
                b.step(1.0 / 60.0, v(0.0, 0.0, 0.0), ALL, at_rest);
            }
        }
    }

    #[test]
    fn only_a_very_hot_barrel_glows() {
        let eye = Eye {
            pos: v(0.0, 0.1, 0.5),
            right: v(1.0, 0.0, 0.0),
            up: v(0.0, 1.0, 0.0),
            back: v(0.0, 0.0, 1.0),
        };
        let (mut b, mut out) = (Barrels::default(), Vec::new());
        burst(&mut b, LMG, 10);
        b.glow(true, &eye, at_rest, &mut out);
        assert!(out.is_empty());
        burst(&mut b, LMG, 60);
        b.glow(true, &eye, at_rest, &mut out);
        assert_eq!(out.len(), STRIDE);
        assert!(out[15] > 0.0);
    }

    #[test]
    fn a_long_burst_smokes_on_after_the_last_shot_and_then_stops() {
        let mut b = Barrels::default();
        burst(&mut b, LMG, 5);
        assert_eq!(b.count(true), 0, "five rounds leave the barrel clean");
        burst(&mut b, LMG, 40);
        assert!(b.heat(7).unwrap().1 && b.count(true) > 0);
        for _ in 0..60 {
            b.step(1.0 / 60.0, v(0.0, 0.0, 0.0), ALL, at_rest);
        }
        assert!(b.count(true) > 5, "a second after the last shot");
        let mut left = 1;
        for _ in 0..1200 {
            left = b.step(1.0 / 60.0, v(0.0, 0.0, 0.0), ALL, at_rest);
        }
        assert_eq!(left, 0, "cold, and forgotten");
    }

    #[test]
    fn a_shot_leaves_its_guns_puff_and_none_when_off() {
        let gun = Gun { puff: 1.0, ..LMG };
        let mut b = Barrels::default();
        b.fired(shot(false), gun, ALL);
        assert_eq!((b.count(false), b.count(true)), (6, 0));
        let mut off = Barrels::default();
        off.fired(
            shot(false),
            gun,
            Settings {
                amount: 0.0,
                limit: 0,
            },
        );
        assert_eq!(off.count(false), 0);
    }

    #[test]
    fn smoke_climbs_and_goes_with_the_wind() {
        let gun = Gun { puff: 1.0, ..LMG };
        let drift = |wind: Vec3| {
            let mut b = Barrels::default();
            b.fired(shot(true), gun, ALL);
            for _ in 0..40 {
                b.step(1.0 / 60.0, wind, ALL, |_| None);
            }
            let n = b.puffs.len() as f32;
            b.puffs
                .iter()
                .fold(v(0.0, 0.0, 0.0), |a, p| a + p.pos.times(1.0 / n))
        };
        let calm = drift(v(0.0, 0.0, 0.0));
        let blown = drift(v(6.0, 0.0, 0.0));
        assert!(
            calm.y > 0.05 && blown.x - calm.x > 0.5,
            "{calm:?} {blown:?}"
        );
    }

    #[test]
    fn the_line_of_sight_is_kept_clear_and_the_limit_drops_the_oldest() {
        let gun = Gun { puff: 3.0, ..LMG };
        let mut b = Barrels::default();
        b.fired(shot(true), gun, ALL);
        b.step(0.1, v(0.0, 0.0, 0.0), ALL, |_| None);
        let eye = |x: f32| Eye {
            pos: v(x, 0.0, 1.2),
            right: v(1.0, 0.0, 0.0),
            up: v(0.0, 1.0, 0.0),
            back: v(0.0, 0.0, 1.0),
        };
        let strongest = |x: f32| {
            let mut out = Vec::new();
            b.draw(true, &eye(x), &mut out);
            assert_eq!(out.len(), b.count(true) * STRIDE);
            out.chunks(STRIDE).map(|q| q[15]).fold(0.0, f32::max)
        };
        assert!(strongest(0.0) < strongest(0.5) * 0.5);
        b.step(
            0.01,
            v(0.0, 0.0, 0.0),
            Settings {
                amount: 1.0,
                limit: 3,
            },
            |_| None,
        );
        assert_eq!(b.count(true), 3);
    }

    #[test]
    fn a_gun_not_drawn_cools_without_smoke_and_another_in_its_place_is_cold() {
        let mut b = Barrels::default();
        burst(&mut b, LMG, 45);
        for _ in 0..180 {
            b.step(1.0 / 60.0, v(0.0, 0.0, 0.0), ALL, |_| None);
        }
        assert_eq!(b.count(true), 0);
        assert!(b.heat(7).unwrap().1);
        b.fired(shot(true), Gun { heat: 0.01, ..LMG }, ALL);
        assert_eq!(b.heat(7), Some((0.01, false)));
    }
}
