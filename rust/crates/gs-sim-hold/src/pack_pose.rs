//! The held-weapon steps of the two zz weapon packs: `ZzModernWeaponPose.offset`, `ZzWeaponAnim.pose` and
//! `ZzSlingStrap.place`. Each follows its script's operations in order, so the answer is the script's to the bit.

use crate::{Key, euler_degrees, smoothstep01};
use gs_sim_math::{Vec3, Xform, clampf, lerp_f32, maxf};
use std::f64::consts::TAU;

/// The script's `smoothstep(from, to, s)` for two different ends.
#[inline]
pub fn smoothstep(from: f64, to: f64, s: f64) -> f64 {
    let s = clampf((s - from) / (to - from), 0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// `Vector3(x, y, z)` from three script floats.
#[inline]
fn vec(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

/// `Vector3.lerp`.
#[inline]
fn lerp(a: Vec3, b: Vec3, weight: f64) -> Vec3 {
    let w = weight as f32;
    Vec3::new(
        lerp_f32(a.x, b.x, w),
        lerp_f32(a.y, b.y, w),
        lerp_f32(a.z, b.z, w),
    )
}

/// `ZzModernWeaponPose._sample`: smoothstep between neighbouring keys; zeros for no track or a time that is no number.
pub fn sample_eased(keys: &[Key], t: f64) -> (Vec3, Vec3) {
    let Some(last) = keys.last().filter(|_| keys.len() >= 2 && t.is_finite()) else {
        return (Vec3::default(), Vec3::default());
    };
    let t = clampf(t, 0.0, 1.0);
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if t <= b.t {
            let f = smoothstep01(clampf((t - a.t) / maxf(b.t - a.t, 0.0001), 0.0, 1.0));
            return (lerp(a.pos, b.pos, f), lerp(a.rot, b.rot, f));
        }
    }
    (last.pos, last.rot)
}

/// The modern pack's key tables, kept between frames.
#[derive(Default)]
pub struct ModernPose {
    pub draw: Vec<Key>,
    pub reload: Vec<Key>,
    pub action: Vec<Key>,
}

/// What `ZzModernWeaponPose.offset` reads. A track that does not play has a time that is no number (draw) or below zero.
#[derive(Clone, Copy)]
pub struct ModernIn {
    pub clock: f64,
    pub walk: f64,
    pub aim: f64,
    /// `aim_eased()`.
    pub aimed: f64,
    pub draw: f64,
    pub reload: f64,
    pub action: f64,
    pub kick_pitch: f64,
    pub kick_back: f64,
    pub kick_yaw: f64,
    pub scale: f64,
}

const AIM_PITCH_SHARE: f64 = 0.6;
const AIM_BACK_SHARE: f64 = 0.3;

impl ModernPose {
    /// `ZzModernWeaponPose.offset`.
    pub fn offset(&self, h: &ModernIn) -> Xform {
        let steady = 1.0 - 0.8 * h.aim;
        let bob = (h.clock * 9.0).sin();
        let mut pos = vec((h.clock * 4.5).sin() * 0.008, bob * bob * 0.010, 0.0)
            .scale(h.walk)
            .scale(steady);
        pos = pos
            + vec(
                (h.clock * 1.3).sin() * 0.002,
                (h.clock * 1.9).sin() * 0.0025,
                0.0,
            )
            .scale(steady);
        let mut rot = vec(
            (h.clock * 1.9).sin() * 0.4,
            (h.clock * 1.3).sin() * 0.3,
            0.0,
        )
        .scale(steady);
        let mut add = |(p, r): (Vec3, Vec3)| {
            pos = pos + p;
            rot = rot + r;
        };
        add(sample_eased(&self.draw, h.draw));
        if h.reload >= 0.0 {
            add(sample_eased(&self.reload, h.reload));
        }
        if h.action >= 0.0 {
            add(sample_eased(&self.action, h.action));
        }
        rot = rot
            + vec(
                h.kick_pitch * (1.0 + (AIM_PITCH_SHARE - 1.0) * h.aimed),
                h.kick_yaw,
                0.0,
            );
        pos = pos
            + vec(
                0.0,
                0.0,
                h.kick_back * (1.0 + (AIM_BACK_SHARE - 1.0) * h.aimed),
            );
        pos = pos.scale(h.scale);
        let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
        if !(finite(pos) && finite(rot)) {
            return Xform::IDENTITY;
        }
        Xform {
            rows: euler_degrees(rot),
            origin: pos,
        }
    }
}

/// `ZzWeaponPose._hermite` over one field.
fn hermite(k: &[Key], i: usize, u: f64, span: f64, field: fn(&Key) -> Vec3) -> Vec3 {
    let (p0, p1) = (field(&k[i]), field(&k[i + 1]));
    let mut m0 = Vec3::default();
    let mut m1 = Vec3::default();
    if i > 0 {
        m0 = (p1 - field(&k[i - 1]))
            .div_scalar(maxf(k[i + 1].t - k[i - 1].t, 0.0001))
            .scale(span);
    }
    if i + 2 < k.len() {
        m1 = (field(&k[i + 2]) - p0)
            .div_scalar(maxf(k[i + 2].t - k[i].t, 0.0001))
            .scale(span);
    }
    let u2 = u * u;
    let u3 = u2 * u;
    p0.scale(2.0 * u3 - 3.0 * u2 + 1.0)
        + m0.scale(u3 - 2.0 * u2 + u)
        + p1.scale(-2.0 * u3 + 3.0 * u2)
        + m1.scale(u3 - u2)
}

/// `ZzWeaponPose.sample`; `mirror` is the left slash, the right one's keys flipped.
pub fn sample_swing(k: &[Key], mirror: bool, t: f64, heft: f64) -> (Vec3, Vec3) {
    if k.len() < 2 {
        return (Vec3::default(), Vec3::default());
    }
    let t = clampf(t, 0.0, 1.0);
    let mut i = 0;
    while i < k.len() - 2 && t > k[i + 1].t {
        i += 1;
    }
    let span = maxf(k[i + 1].t - k[i].t, 0.0001);
    let u = clampf((t - k[i].t) / span, 0.0, 1.0);
    let mut pos = hermite(k, i, u, span, |key| key.pos).scale(heft);
    let mut rot = hermite(k, i, u, span, |key| key.rot).scale(heft);
    if mirror {
        pos.x = -pos.x;
        rot.z = -rot.z;
        rot.y = -rot.y;
    }
    (pos, rot)
}

/// One swing style's keys.
#[derive(Default)]
pub struct Swing {
    pub keys: Vec<Key>,
    pub mirror: bool,
}

/// The medieval pack's swing tables and the held weapon's raised and guarding poses.
#[derive(Default)]
pub struct MedievalPose {
    /// By `ZzWeaponPose.Style`; 0 (none) stays empty.
    pub swings: Vec<Swing>,
    pub aim_pos: Vec3,
    pub aim_rot: Vec3,
    pub guard_pos: Vec3,
    pub guard_rot: Vec3,
}

/// What `ZzWeaponAnim.pose` reads.
#[derive(Clone, Copy)]
pub struct MedievalIn {
    /// The style that is swinging, 0 for none.
    pub style: usize,
    /// How far through the swing (`style_t / maxf(style_dur, 0.001)`).
    pub swing: f64,
    pub heft: f64,
    /// How far a bow is raised; zero for anything else.
    pub aim: f64,
    /// How far through a crossbow's load, below zero when it is not loading.
    pub load: f64,
    pub block: f64,
    /// `inspect_phase()`, below zero when nobody is looking it over.
    pub inspect: f64,
    pub holstered: f64,
    /// In use: no breathing.
    pub busy: bool,
    pub breath: f64,
    pub kick: f64,
}

impl MedievalPose {
    /// `ZzWeaponAnim.pose`'s position and turn (degrees).
    pub fn pose(&self, h: &MedievalIn) -> (Vec3, Vec3) {
        let (mut pos, mut rot) = match self.swings.get(h.style) {
            Some(s) => sample_swing(&s.keys, s.mirror, h.swing, h.heft),
            None => (Vec3::default(), Vec3::default()),
        };
        pos = pos + self.aim_pos.scale(h.aim);
        rot = rot + self.aim_rot.scale(h.aim);
        if h.load >= 0.0 {
            let p = h.load;
            let up = smoothstep(0.0, 0.14, p) * (1.0 - smoothstep(0.84, 1.0, p));
            let crank =
                (p * TAU * 3.0).sin() * smoothstep(0.14, 0.3, p) * (1.0 - smoothstep(0.62, 0.8, p));
            pos = pos + (vec(0.0, 0.07, 0.12).scale(up) + vec(0.0, 0.0, 0.025).scale(crank));
            rot = rot + (vec(34.0, 0.0, 0.0).scale(up) + vec(0.0, 0.0, 5.0).scale(crank));
            if p > 0.62 {
                rot = rot
                    + vec(-16.0, 0.0, 8.0)
                        .scale(smoothstep(0.62, 0.8, p))
                        .scale(1.0 - smoothstep(0.84, 1.0, p));
            }
        }
        if h.block > 0.0 {
            let w = smoothstep01(h.block);
            pos = lerp(pos, self.guard_pos + pos.scale(0.25), w);
            rot = lerp(rot, self.guard_rot + rot.scale(0.25), w);
        }
        if h.inspect >= 0.0 {
            let ph = h.inspect;
            let env = smoothstep(0.0, 0.18, ph) * (1.0 - smoothstep(0.82, 1.0, ph));
            pos = pos + vec(-0.10, 0.10, -0.08).scale(env);
            rot = rot
                + vec(
                    -24.0 * env + 10.0 * (ph * TAU * 2.0).sin() * env,
                    150.0 * (ph * TAU).sin() * env,
                    14.0 * (ph * TAU * 2.0).sin() * env,
                );
        }
        if h.holstered > 0.0 {
            let s = smoothstep01(h.holstered);
            pos = pos + vec(0.14, -0.62, 0.16).scale(s);
            rot = rot + vec(-55.0, 0.0, 25.0).scale(s);
        }
        let calm = if h.busy {
            0.0
        } else {
            (1.0 - h.block) * (1.0 - h.holstered)
        };
        if calm > 0.0 {
            let br = (h.breath * TAU / 3.4).sin();
            let drift = (h.breath * TAU / 5.1).sin();
            pos = pos + vec(0.004 * drift, 0.007 * br, 0.0).scale(calm);
            rot = rot + vec(0.9 * br, 0.6 * drift, 0.4 * br).scale(calm);
        }
        if h.kick > 0.0 {
            pos = pos + vec(0.0, 0.008, 0.03).scale(h.kick);
            rot = rot + vec(2.5, 0.0, 0.0).scale(h.kick);
        }
        (pos, rot)
    }
}

/// The strap's path on the back and in the hands, and its webbing (`ZzSlingStrap`'s constants).
#[derive(Default)]
pub struct Strap {
    pub held: Vec<Vec3>,
    pub back: Vec<Vec3>,
    pub path_height: f64,
    pub width: f64,
    pub thickness: f64,
}

/// Where the strap hangs this frame, `ZzSlingStrap.place`'s arguments.
#[derive(Clone, Copy)]
pub struct StrapIn {
    pub fig: Xform,
    pub height: f64,
    pub front: Vec3,
    pub rear: Vec3,
    pub amount: f64,
    pub slung: f64,
}

impl Strap {
    /// `ZzSlingStrap.place`: each link's transform; `None` for a link too short to show.
    pub fn links(&self, h: &StrapIn) -> Vec<Option<Xform>> {
        let k = h.height / self.path_height;
        let mut points = Vec::with_capacity(self.back.len() + 2);
        points.push(h.front);
        for (held, back) in self.held.iter().zip(&self.back) {
            points.push(h.fig.xform(lerp(*held, *back, h.slung).scale(k)));
        }
        points.push(h.rear);
        let wide = self.width * k * h.amount;
        let thick = self.thickness * k;
        points
            .windows(2)
            .map(|pair| link(pair[0], pair[1], h.fig.origin, wide, thick))
            .collect()
    }
}

/// One link from `a` to `b`, its wide side away from the figure's spine.
fn link(a: Vec3, b: Vec3, spine: Vec3, wide: f64, thick: f64) -> Option<Xform> {
    let along = b - a;
    let length = along.length() as f64;
    if length < 0.0001 {
        return None;
    }
    let middle = (a + b).scale(0.5);
    let mut out = middle - spine;
    out.y = 0.0;
    let dir = along.div_scalar(length);
    let across = dir.cross(out);
    let side = if across.length_squared() as f64 > 1e-8 {
        across.normalized()
    } else {
        dir.cross(Vec3::new(0.0, 1.0, 0.0)).normalized()
    };
    let normal = side.cross(dir).normalized();
    let (x, y, z) = (side.scale(wide), normal.scale(thick), dir.scale(length));
    Some(Xform {
        rows: [
            Vec3::new(x.x, y.x, z.x),
            Vec3::new(x.y, y.y, z.y),
            Vec3::new(x.z, y.z, z.z),
        ],
        origin: middle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(t: f64, x: f32) -> Key {
        Key {
            t,
            pos: Vec3::new(x, 0.0, 0.0),
            rot: Vec3::new(0.0, x, x),
        }
    }

    const STILL: ModernIn = ModernIn {
        clock: 0.0,
        walk: 0.0,
        aim: 0.0,
        aimed: 0.0,
        draw: f64::NAN,
        reload: -1.0,
        action: -1.0,
        kick_pitch: 0.0,
        kick_back: 0.0,
        kick_yaw: 0.0,
        scale: 1.0,
    };

    const REST: MedievalIn = MedievalIn {
        style: 0,
        swing: 0.0,
        heft: 1.0,
        aim: 0.0,
        load: -1.0,
        block: 0.0,
        inspect: -1.0,
        holstered: 0.0,
        busy: true,
        breath: 0.0,
        kick: 0.0,
    };

    #[test]
    fn eased_keys_hold_their_ends_and_refuse_no_number() {
        let keys = [key(0.0, 1.0), key(0.5, 3.0), key(0.9, 5.0)];
        assert_eq!(sample_eased(&keys, -2.0).0.x, 1.0);
        assert_eq!(sample_eased(&keys, 0.25).0.x, 2.0);
        assert_eq!(sample_eased(&keys, 1.0).0.x, 5.0);
        assert_eq!(sample_eased(&keys, f64::NAN).0, Vec3::default());
        assert_eq!(sample_eased(&keys[..1], 0.5).0, Vec3::default());
    }

    #[test]
    fn a_still_gun_adds_nothing_and_a_bad_number_adds_nothing() {
        let pose = ModernPose::default();
        assert_eq!(pose.offset(&STILL), Xform::IDENTITY);
        let bad = ModernIn {
            kick_back: f64::INFINITY,
            ..STILL
        };
        assert_eq!(pose.offset(&bad), Xform::IDENTITY);
        let kicked = ModernIn {
            kick_back: 0.1,
            aimed: 1.0,
            ..STILL
        };
        assert!((pose.offset(&kicked).origin.z - 0.03).abs() < 1e-6);
    }

    #[test]
    fn a_swing_passes_its_keys_and_mirrors() {
        let keys = [key(0.0, 0.0), key(0.5, 2.0), key(1.0, 0.0)];
        assert_eq!(sample_swing(&keys, false, 0.5, 1.0).0.x, 2.0);
        let (pos, rot) = sample_swing(&keys, true, 0.5, 0.5);
        assert_eq!((pos.x, rot.y, rot.z), (-1.0, -1.0, -1.0));
        assert_eq!(sample_swing(&[], false, 0.5, 1.0).0, Vec3::default());
    }

    #[test]
    fn a_guard_blends_to_its_pose_and_a_stow_drops() {
        let pose = MedievalPose {
            guard_pos: Vec3::new(1.0, 2.0, 3.0),
            ..Default::default()
        };
        assert_eq!(pose.pose(&REST), (Vec3::default(), Vec3::default()));
        let up = MedievalIn { block: 1.0, ..REST };
        assert_eq!(pose.pose(&up).0, Vec3::new(1.0, 2.0, 3.0));
        let stowed = MedievalIn {
            holstered: 1.0,
            ..REST
        };
        assert_eq!(pose.pose(&stowed).0, Vec3::new(0.14, -0.62, 0.16));
    }

    #[test]
    fn a_strap_joins_its_ends_and_hides_a_link_of_no_length() {
        let strap = Strap {
            held: vec![Vec3::default(); 2],
            back: vec![Vec3::new(0.0, 1.0, 1.0), Vec3::new(0.0, 1.0, 1.0)],
            path_height: 1.8,
            width: 0.032,
            thickness: 0.006,
        };
        let links = strap.links(&StrapIn {
            fig: Xform::IDENTITY,
            height: 1.8,
            front: Vec3::new(0.0, 1.0, 0.0),
            rear: Vec3::new(0.0, 0.0, 1.0),
            amount: 1.0,
            slung: 1.0,
        });
        assert_eq!(links.len(), 3);
        assert!(links[1].is_none());
        let first = links[0].expect("a link shows");
        assert_eq!(first.origin, Vec3::new(0.0, 1.0, 0.5));
        assert_eq!(first.rows[2].z, 1.0);
        assert!((first.rows[0].x.abs() - 0.032).abs() < 1e-6);
    }
}
