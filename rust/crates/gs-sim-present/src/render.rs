//! The remote-body render stages of game-fatal-contact's `FcPlayer.present`, for a whole frame of bodies:
//! the held gun's retell gate and shot count (`r_held`), the name tag's screen-parallel transform (`r_tag`) and the
//! figure's motion numbers (`r_anim`). In the script's order and precision: f32 where the engine computes in
//! `real_t`, f64 where the script computes in floats.

use std::collections::HashMap;

/// `AwWeaponNet.uses_between`: shots from [param previous] to [param now] on a sequence that wraps at [param wrap].
pub fn uses_between(previous: i64, now: i64, wrap: i64) -> i64 {
    if wrap == 0 {
        return 0;
    }
    let mut d = (now - previous) % wrap;
    if d < 0 {
        d += wrap;
    }
    d
}

/// What one body's held gun was last told (`_held_told*` and `_seen_fire_seq` in script), with the script's
/// starting values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldSlot {
    pub told: i64,
    pub state: i64,
    pub charge: f64,
    pub seen: i64,
}

impl Default for HeldSlot {
    fn default() -> Self {
        Self {
            told: 0,
            state: -1,
            charge: 0.0,
            seen: 0,
        }
    }
}

/// One body's held-gun inputs of a frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeldIn {
    /// A body this client only draws (the retell gate applies only to those).
    pub remote: bool,
    /// switching | reloading << 1 | aiming << 2 | shown << 3.
    pub state: i64,
    pub charge: f64,
    /// The gun is the one last told and the one equipped.
    pub same: bool,
    pub seq: i64,
}

/// One frame of `_present_held`'s gate for one body: whether the hooks are told again, and how many shots the
/// sequence moved by. Updates [param slot] the way the script updates its members.
pub fn held_step(slot: &mut HeldSlot, i: &HeldIn, retell: i64, wrap: i64) -> (bool, i64) {
    slot.told += 1;
    let keep = i.remote
        && slot.told < retell
        && i.state == slot.state
        && i.charge == slot.charge
        && i.same;
    if !keep {
        slot.told = 0;
        slot.state = i.state;
        slot.charge = i.charge;
    }
    let fired = uses_between(slot.seen, i.seq, wrap);
    slot.seen = i.seq;
    (!keep, fired)
}

/// The state bits that decide whether a gun is drawn (switching 1, shown 8), and their value when it plainly is.
const HELD_SHOWS: i64 = 1 | 8;
const HELD_SHOWN: i64 = 8;

/// Every body's held-gun slot, by instance id, kept between frames until the caller forgets it (a body that is
/// not drawn for a while keeps what it was told, as the script's members do).
#[derive(Default)]
pub struct HeldGate {
    slots: HashMap<i64, HeldSlot>,
    /// One code per body of the last [method step]: `fired << 1 | tell`.
    pub codes: Vec<i64>,
}

impl HeldGate {
    /// One frame over [param ids] and [param inputs] (the same length).
    pub fn step(&mut self, ids: &[i64], inputs: &[HeldIn], retell: i64, wrap: i64) {
        self.codes.clear();
        for (id, i) in ids.iter().zip(inputs) {
            let slot = self.slots.entry(*id).or_default();
            let (tell, fired) = held_step(slot, i, retell, wrap);
            self.codes.push((fired << 1) | i64::from(tell));
        }
    }

    /// [method step], answering only the guns with something to do: `(index, code)` of every gun [method step] tells
    /// again or fires, one that is hidden or switching, and one of [param watched] (its script reads more each frame).
    pub fn step_due(
        &mut self,
        ids: &[i64],
        inputs: &[HeldIn],
        watched: impl Fn(usize) -> bool,
        retell: i64,
        wrap: i64,
        due: &mut Vec<i64>,
    ) {
        self.step(ids, inputs, retell, wrap);
        due.clear();
        for (n, (code, i)) in self.codes.iter().zip(inputs).enumerate() {
            let at_rest = i.state & HELD_SHOWS == HELD_SHOWN;
            if *code != 0 || !at_rest || watched(n) {
                due.extend([n as i64, *code]);
            }
        }
    }

    /// The slot of body [param id], if it has one.
    pub fn slot(&self, id: i64) -> Option<&HeldSlot> {
        self.slots.get(&id)
    }

    /// Starts body [param id] from [param slot] (what the script had told it), replacing any slot it had.
    pub fn seed(&mut self, id: i64, slot: HeldSlot) {
        self.slots.insert(id, slot);
    }

    /// Forgets body [param id] (it was freed or rebuilt its gun).
    pub fn forget(&mut self, id: i64) {
        self.slots.remove(&id);
    }

    /// Forgets every body.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.codes.clear();
    }
}

/// A basis as the engine stores it: three rows.
pub type Rows = [[f32; 3]; 3];

/// `basis.scaled_local(Vector3.ONE * scale)`, which scales each row by the vector (`Basis.scale_local`):
/// [param scale] is the script's float, rounded to `real_t` as the vector product does.
pub fn tag_basis(basis: &Rows, scale: f64) -> Rows {
    let s = 1.0f32 * scale as f32;
    let mut out = *basis;
    for row in out.iter_mut() {
        for cell in row.iter_mut() {
            *cell *= s;
        }
    }
    out
}

/// `Vector3.is_zero_approx` of the eye minus the tag point.
pub fn zero_approx(v: [f32; 3]) -> bool {
    const EPS: f32 = 0.00001;
    v.iter().all(|c| c.abs() < EPS)
}

/// The motion numbers `_animate_figure` computes from a body's drawn state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnimIn {
    pub velocity: [f32; 3],
    pub position: [f32; 3],
    pub wall_normal: [f32; 3],
    /// The controller's radius (script float).
    pub radius: f64,
    /// The drawn pitch in degrees (script float).
    pub pitch: f64,
    pub previous_seq: i64,
    pub seq: i64,
    pub melee: bool,
}

/// What `_animate_figure` hands the figure, computed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnimOut {
    /// `Vector2(v.x, v.z).length()`.
    pub speed: f32,
    /// `deg_to_rad(pitch)`.
    pub aim: f64,
    /// `Plane(n, p - n * radius)` or the empty plane when there is no wall: normal x, y, z and d.
    pub wall: [f32; 4],
    /// A melee swing starts this frame.
    pub swing: bool,
}

/// One body's `_animate_figure` numbers.
pub fn anim_one(i: &AnimIn, wrap: i64) -> AnimOut {
    let v = i.velocity;
    let speed = (v[0] * v[0] + v[2] * v[2]).sqrt();
    let aim = i.pitch * (std::f64::consts::PI / 180.0);
    let n = i.wall_normal;
    let wall = if n != [0.0, 0.0, 0.0] {
        let r = i.radius as f32;
        let p = [
            i.position[0] - n[0] * r,
            i.position[1] - n[1] * r,
            i.position[2] - n[2] * r,
        ];
        [n[0], n[1], n[2], n[0] * p[0] + n[1] * p[1] + n[2] * p[2]]
    } else {
        [0.0; 4]
    };
    let swing = uses_between(i.previous_seq, i.seq, wrap) > 0 && i.melee;
    AnimOut {
        speed,
        aim,
        wall,
        swing,
    }
}

/// The ground speed below which a stride is not cut, in m/s (`FcPlayerFigure.STRIDE_MIN_SPEED`).
pub const STRIDE_MIN_SPEED: f64 = 0.3;
/// How fast the stride's scale falls to a blocked body's covered ground, per second (`STRIDE_EASE_HZ`).
pub const STRIDE_EASE_HZ: f64 = 10.0;

/// What a body's stride carries from frame to frame, as the script keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stride {
    /// Where the body was drawn when its clip last stepped (x, z); `None` before its first step.
    pub from: Option<[f32; 2]>,
    pub scale: f64,
}

/// `FcPlayerFigure._stride_velocity`: [param velocity] with its ground part cut to the ground the body, now at
/// [param at] (x, z), covered in [param delta] seconds. Steps [param stride].
pub fn stride_velocity(
    stride: &mut Stride,
    velocity: [f32; 3],
    at: [f32; 2],
    delta: f64,
) -> [f32; 3] {
    let length = |x: f32, z: f32| f64::from((x * x + z * z).sqrt());
    let speed = length(velocity[0], velocity[2]);
    let target = match stride.from {
        Some(from) if delta > 0.0 && speed > STRIDE_MIN_SPEED => {
            (length(at[0] - from[0], at[1] - from[1]) / (delta * speed)).clamp(0.0, 1.0)
        }
        _ => 1.0,
    };
    stride.from = Some(at);
    stride.scale = if target < stride.scale {
        stride.scale + (target - stride.scale) * (1.0 - (-STRIDE_EASE_HZ * delta).exp())
    } else {
        target
    };
    let kept = speed * stride.scale >= STRIDE_MIN_SPEED || speed <= STRIDE_MIN_SPEED;
    let cut = if kept { stride.scale } else { 0.0 };
    [
        (f64::from(velocity[0]) * cut) as f32,
        velocity[1],
        (f64::from(velocity[2]) * cut) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stride_is_cut_to_the_ground_covered() {
        let mut s = Stride {
            from: None,
            scale: 1.0,
        };
        let v = [3.0, -1.0, 4.0];
        // A first step has no ground to measure.
        assert_eq!(stride_velocity(&mut s, v, [0.0, 0.0], 0.1), v);
        // Blocked: the scale eases down, the fall speed is left alone.
        let blocked = stride_velocity(&mut s, v, [0.0, 0.0], 0.1);
        assert!((s.scale - (-1.0f64).exp()).abs() < 1e-12);
        assert!(blocked[0] < 1.2 && blocked[0] > 1.0 && blocked[1] == -1.0);
        for _ in 0..10 {
            stride_velocity(&mut s, v, [0.0, 0.0], 0.1);
        }
        // Under the floor speed the body stands.
        assert_eq!(
            stride_velocity(&mut s, v, [0.0, 0.0], 0.1),
            [0.0, -1.0, 0.0]
        );
        // Free again: the scale rises at once.
        assert_eq!(stride_velocity(&mut s, v, [3.0, 4.0], 0.1), v);
        assert_eq!(s.scale, 1.0);
        // A drift under the floor speed is never cut.
        let drift = [0.1, 0.0, 0.1];
        assert_eq!(stride_velocity(&mut s, drift, [3.0, 4.0], 0.1), drift);
    }

    #[test]
    fn uses_between_wraps() {
        assert_eq!(uses_between(5, 7, 256), 2);
        assert_eq!(uses_between(250, 3, 256), 9);
        assert_eq!(uses_between(7, 7, 256), 0);
        assert_eq!(uses_between(1, 2, 0), 0);
    }

    #[test]
    fn held_gate_retells_on_change_and_every_retell_frames() {
        let mut s = HeldSlot::default();
        let i = HeldIn {
            remote: true,
            state: 8,
            charge: 0.0,
            same: true,
            seq: 0,
        };
        // First frame: state -1 differs, told.
        assert_eq!(held_step(&mut s, &i, 4, 256), (true, 0));
        assert_eq!(held_step(&mut s, &i, 4, 256), (false, 0));
        assert_eq!(held_step(&mut s, &i, 4, 256), (false, 0));
        assert_eq!(held_step(&mut s, &i, 4, 256), (false, 0));
        // told reaches 4: told again.
        assert_eq!(held_step(&mut s, &i, 4, 256), (true, 0));
        let fire = HeldIn { seq: 3, ..i };
        assert_eq!(held_step(&mut s, &fire, 4, 256), (false, 3));
        let other = HeldIn {
            same: false,
            ..fire
        };
        assert_eq!(held_step(&mut s, &other, 4, 256), (true, 0));
        let local = HeldIn {
            remote: false,
            ..fire
        };
        assert_eq!(held_step(&mut s, &local, 4, 256), (true, 0));
    }

    #[test]
    fn held_gate_keeps_slots_by_id() {
        let mut g = HeldGate::default();
        let i = HeldIn {
            remote: true,
            state: 8,
            same: true,
            ..Default::default()
        };
        g.step(&[1, 2], &[i, HeldIn { seq: 2, ..i }], 30, 256);
        assert_eq!(g.codes, vec![1, (2 << 1) | 1]);
        g.step(&[2], &[HeldIn { seq: 2, ..i }], 30, 256);
        assert_eq!(g.codes, vec![0]);
        assert_eq!(g.slot(1).map(|s| s.told), Some(0));
        g.forget(1);
        assert!(g.slot(1).is_none());
        g.seed(
            3,
            HeldSlot {
                told: 2,
                state: 8,
                charge: 0.0,
                seen: 5,
            },
        );
        g.step(&[3], &[HeldIn { seq: 6, ..i }], 30, 256);
        assert_eq!(g.codes, vec![1 << 1]);
        assert_eq!(g.slot(3).map(|s| s.told), Some(3));
    }

    #[test]
    fn held_step_due_answers_only_guns_with_work() {
        let mut g = HeldGate::default();
        let i = HeldIn {
            remote: true,
            state: 8,
            same: true,
            ..Default::default()
        };
        let ids = [1, 2, 3, 4, 5];
        let mut due = vec![9];
        g.step_due(&ids, &[i; 5], |_| false, 30, 256, &mut due);
        // The first frame tells every gun.
        assert_eq!(due, vec![0, 1, 1, 1, 2, 1, 3, 1, 4, 1]);
        g.step_due(&ids, &[i; 5], |_| false, 30, 256, &mut due);
        assert!(due.is_empty());
        // One fired, one watched, one hidden for a second frame (told already, still hidden each frame).
        let hidden = HeldIn { state: 0, ..i };
        let shot = HeldIn { seq: 1, ..i };
        let now = [i, shot, i, hidden, i];
        g.step_due(&ids, &now, |n| n == 2, 30, 256, &mut due);
        assert_eq!(due, vec![1, 2, 2, 0, 3, 1]);
        g.step_due(&ids, &now, |_| false, 30, 256, &mut due);
        assert_eq!(due, vec![3, 0]);
    }

    #[test]
    fn held_gate_keeps_bodies_not_stepped_until_forgotten() {
        let mut g = HeldGate::default();
        let i = HeldIn::default();
        g.step(&[1], &[HeldIn { seq: 7, ..i }], 30, 256);
        for _ in 0..1000 {
            g.step(&[2], &[i], 30, 256);
        }
        assert_eq!(g.slot(1).map(|s| s.seen), Some(7));
        g.forget(1);
        assert!(g.slot(1).is_none());
        assert!(g.slot(2).is_some());
    }

    #[test]
    fn tag_basis_scales_columns() {
        let b = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let t = tag_basis(&b, 2.0);
        assert_eq!(t, [[0.0, -2.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
    }

    #[test]
    fn anim_numbers() {
        let o = anim_one(
            &AnimIn {
                velocity: [3.0, 1.0, 4.0],
                position: [1.0, 2.0, 3.0],
                wall_normal: [1.0, 0.0, 0.0],
                radius: 0.5,
                pitch: 90.0,
                previous_seq: 1,
                seq: 2,
                melee: true,
            },
            256,
        );
        assert_eq!(o.speed, 5.0);
        assert_eq!(o.aim, 90.0 * (std::f64::consts::PI / 180.0));
        assert_eq!(o.wall, [1.0, 0.0, 0.0, 0.5]);
        assert!(o.swing);
        let still = anim_one(&AnimIn::default(), 256);
        assert_eq!(still.wall, [0.0; 4]);
        assert!(!still.swing);
    }
}
