//! The dots.

use std::collections::{HashMap, HashSet};

/// Floats of one instance in a 2D MultiMesh buffer with colours and custom data.
pub const FLOATS: usize = 16;
/// The buffer grows in steps of this many instances, so the MultiMesh is not remade as players come and go.
const STEP: usize = 32;
/// Seconds a new shot's ring takes to open.
const PING: f64 = 0.5;
/// A gap between frames longer than this forgets the fire counts: what moved in it is not a shot seen.
const STALE: f64 = 0.5;
/// Fire counts wrap here.
const WRAP: i64 = 4096;

/// What the viewer and the server's rules say, for one frame.
#[derive(Clone, Copy, Default)]
pub struct View {
    pub now: f64,
    /// The viewer's feet.
    pub eye: [f32; 3],
    /// What is up on the radar, radians (0 is -Z).
    pub yaw: f64,
    pub pixels_per_metre: f64,
    pub half: [f32; 2],
    pub circle: bool,
    pub viewer_id: i64,
    pub viewer_team: i64,
    pub sided: bool,
    pub team_on: bool,
    pub enemy_on: bool,
    pub always: bool,
    pub shot_time: f64,
    pub shot_fade: f64,
    pub floor_band: f64,
    pub floor_alpha: f64,
    pub margin: f64,
    pub team_colour: [f32; 3],
    pub enemy_colour: [f32; 3],
}

/// One player as read on this frame.
#[derive(Clone, Copy, Default)]
pub struct Body {
    pub id: i64,
    pub team: i64,
    pub pos: [f32; 3],
    /// Degrees.
    pub yaw: f64,
    pub alive: bool,
    pub fire_count: i64,
    /// Whether what is in hand is a gun (a swung blade or a thrown grenade gives nobody away).
    pub loud: bool,
}

#[derive(Clone, Copy)]
struct Mark {
    at: f64,
    pos: [f32; 3],
    yaw: f64,
}

/// The fire counts and shot marks of a match.
#[derive(Default)]
pub struct Radar {
    seen: HashMap<i64, i64>,
    marks: HashMap<i64, Mark>,
    fired: HashSet<i64>,
    last: f64,
    buffer: Vec<f32>,
    count: usize,
}

impl Radar {
    pub fn clear(&mut self) {
        self.seen.clear();
        self.marks.clear();
        self.fired.clear();
        self.count = 0;
    }

    /// The players whose count moved on this frame, before [`Self::frame`] decides what that marks: the caller asks what
    /// only these hold. A player seen for the first time, or after a gap, has not fired.
    pub fn scan(&mut self, now: f64, id: i64, fire_count: i64) -> bool {
        if now - self.last > STALE {
            self.seen.clear();
        }
        let before = self.seen.insert(id, fire_count).unwrap_or(fire_count);
        let fresh = (fire_count - before).rem_euclid(WRAP);
        fresh > 0 && fresh < WRAP / 2
    }

    /// The dots of `bodies`; `fired` holds the ids [`Self::scan`] named that have a gun in hand.
    pub fn frame(&mut self, view: &View, bodies: &[Body]) -> (&[f32], usize) {
        self.last = view.now;
        self.buffer.clear();
        self.count = 0;
        for b in bodies {
            if !b.alive {
                self.marks.remove(&b.id);
                continue;
            }
            if b.loud {
                self.marks.insert(
                    b.id,
                    Mark {
                        at: view.now,
                        pos: b.pos,
                        yaw: b.yaw,
                    },
                );
            }
            if b.id != view.viewer_id {
                self.dot(view, b);
            }
        }
        let room = self.count.div_ceil(STEP).max(1) * STEP;
        self.buffer.resize(room * FLOATS, 0.0);
        (&self.buffer, self.count)
    }

    fn dot(&mut self, v: &View, b: &Body) {
        let mate = v.sided && v.viewer_team >= 0 && b.team == v.viewer_team;
        let mark = self.marks.get(&b.id).copied();
        let age = mark.map_or(f64::INFINITY, |m| v.now - m.at);
        let (pos, yaw, mut strength, keep_at_edge) = if mate {
            if !v.team_on {
                return;
            }
            (b.pos, b.yaw, 1.0, true)
        } else if !v.enemy_on {
            return;
        } else if v.always {
            (b.pos, b.yaw, 1.0, true)
        } else {
            let strength = shot_strength(age, v.shot_time, v.shot_fade);
            match mark {
                Some(m) if strength > 0.0 => (m.pos, m.yaw, strength, false),
                _ => return,
            }
        };
        let mut at = to_radar(v.eye, v.yaw, pos, v.pixels_per_metre);
        let mut clamped = 0.0;
        if !inside(at, v.half, v.circle, v.margin) {
            if !keep_at_edge {
                return;
            }
            at = clamp_to_edge(at, v.half, v.circle, v.margin);
            clamped = 1.0;
        }
        let floor = floor_of(pos[1] as f64 - v.eye[1] as f64, v.floor_band);
        if floor != 0.0 {
            strength *= v.floor_alpha;
        }
        let ping = if age < PING { age / PING } else { -1.0 };
        let c = if mate { v.team_colour } else { v.enemy_colour };
        let heading = v.yaw - yaw.to_radians();
        self.buffer.extend_from_slice(&[
            1.0,
            0.0,
            0.0,
            at[0],
            0.0,
            1.0,
            0.0,
            at[1],
            c[0],
            c[1],
            c[2],
            strength as f32,
            heading as f32,
            floor as f32,
            ping as f32,
            clamped,
        ]);
        self.count += 1;
    }
}

/// `Vector2(dx, dz).rotated(yaw) * pixels_per_metre`, in f32 as the engine does it.
pub fn to_radar(eye: [f32; 3], yaw: f64, target: [f32; 3], pixels_per_metre: f64) -> [f32; 2] {
    let (x, y) = (target[0] - eye[0], target[2] - eye[2]);
    let by = yaw as f32;
    let (sine, cosi) = (by.sin(), by.cos());
    let k = pixels_per_metre as f32;
    [(x * cosi - y * sine) * k, (x * sine + y * cosi) * k]
}

pub fn inside(at: [f32; 2], half: [f32; 2], circle: bool, margin: f64) -> bool {
    if circle {
        return (at[0] * at[0] + at[1] * at[1]).sqrt() as f64 <= half[0] as f64 - margin;
    }
    at[0].abs() as f64 <= half[0] as f64 - margin && at[1].abs() as f64 <= half[1] as f64 - margin
}

pub fn clamp_to_edge(at: [f32; 2], half: [f32; 2], circle: bool, margin: f64) -> [f32; 2] {
    if inside(at, half, circle, margin) {
        return at;
    }
    if circle {
        let mut n = at;
        let l = n[0] * n[0] + n[1] * n[1];
        if l != 0.0 {
            let l = l.sqrt();
            n = [n[0] / l, n[1] / l];
        }
        let r = (half[0] as f64 - margin) as f32;
        return [n[0] * r, n[1] * r];
    }
    let k = (at[0].abs() as f64 / (half[0] as f64 - margin).max(1.0))
        .max(at[1].abs() as f64 / (half[1] as f64 - margin).max(1.0));
    let k = k.max(0.0001) as f32;
    [at[0] / k, at[1] / k]
}

/// 1 above, -1 below, 0 on the viewer's floor. A band of 0 or less never splits floors.
pub fn floor_of(dy: f64, band: f64) -> f64 {
    if band <= 0.0 || dy.abs() <= band {
        0.0
    } else if dy > 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// A shot's dot `age` seconds after it: solid, then fading over the last `fade` of `linger`.
pub fn shot_strength(age: f64, linger: f64, fade: f64) -> f64 {
    if age >= linger {
        0.0
    } else if fade <= 0.0 {
        1.0
    } else {
        ((linger - age) / fade).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(now: f64) -> View {
        View {
            now,
            pixels_per_metre: 4.0,
            half: [100.0, 100.0],
            circle: true,
            viewer_id: 1,
            viewer_team: 0,
            sided: true,
            team_on: true,
            enemy_on: true,
            shot_time: 2.0,
            shot_fade: 0.5,
            floor_band: 2.5,
            floor_alpha: 0.5,
            margin: 6.0,
            ..View::default()
        }
    }

    fn body(id: i64, team: i64, z: f32, loud: bool) -> Body {
        Body {
            id,
            team,
            pos: [0.0, 0.0, z],
            alive: true,
            loud,
            ..Body::default()
        }
    }

    #[test]
    fn an_enemy_shows_where_it_shot_and_then_fades_out() {
        let mut radar = Radar::default();
        assert_eq!(radar.frame(&view(1.0), &[body(2, 1, -5.0, false)]).1, 0);
        assert_eq!(radar.frame(&view(1.1), &[body(2, 1, -5.0, true)]).1, 1);
        let (buffer, count) = radar.frame(&view(2.0), &[body(2, 1, -9.0, false)]);
        assert_eq!((count, buffer[7]), (1, -20.0));
        assert_eq!(radar.frame(&view(3.2), &[body(2, 1, -9.0, false)]).1, 0);
    }

    #[test]
    fn a_mate_is_held_at_the_edge_and_faded_on_another_floor() {
        let mut radar = Radar::default();
        let mut far = body(3, 0, -500.0, false);
        far.pos[1] = 6.0;
        let (buffer, count) = radar.frame(&view(1.0), &[far]);
        assert_eq!(count, 1);
        assert_eq!((buffer[7], buffer[11], buffer[13]), (-94.0, 0.5, 1.0));
        assert_eq!(buffer.len(), STEP * FLOATS);
    }

    #[test]
    fn a_count_after_a_gap_is_no_shot() {
        let mut radar = Radar::default();
        assert!(!radar.scan(1.0, 2, 5));
        radar.frame(&view(1.0), &[]);
        assert!(radar.scan(1.1, 2, 6));
        radar.frame(&view(1.1), &[]);
        assert!(!radar.scan(9.0, 2, 20));
    }
}
