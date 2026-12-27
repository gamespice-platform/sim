//! What a player's recorder keeps: the run-up before a start, the run, and the run-out after it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use crate::distance;

pub const FLAG_KEYFRAME: i64 = 1;
pub const FLAG_GROUNDED: i64 = 2;
pub const FLAG_TELEPORT: i64 = 16;
pub const FLAG_BUTTONS: i64 = 32;

const POSITION_SCALE: f64 = 1000.0;
const ANGLE_SCALE: f64 = 10.0;
const MAX_DELTA: i64 = 32767;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub position: [f32; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub flags: i64,
    pub buttons: u8,
}

/// A replay's frames, shared by the recorder that still adds to them and the replay that is read.
#[derive(Clone, Debug, Default)]
pub struct Tape(Arc<Mutex<Vec<Frame>>>);

impl Tape {
    pub fn with<R>(&self, act: impl FnOnce(&mut Vec<Frame>) -> R) -> R {
        act(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn len(&self) -> usize {
        self.with(|frames| frames.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Adds a frame. The buttons bit is the encoder's, never a caller's.
    pub fn push(&self, mut frame: Frame) {
        frame.flags &= !FLAG_BUTTONS;
        self.with(|frames| frames.push(frame));
    }
}

/// What a fed frame brought about, for a caller that has to act on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fed {
    /// The run-out is complete: the replay can be written.
    pub trail_done: bool,
    /// The first frame past the cap.
    pub overflowed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Feed {
    /// Further than this in a tick is marked as a teleport.
    pub teleport_distance: f64,
    /// Frames of run-up kept, and the most a run records.
    pub pre_cap: usize,
    pub run_cap: usize,
    pub recording: bool,
    pub overflowed: i64,
    run: Option<Tape>,
    pre: VecDeque<Frame>,
    trail: Option<(Tape, i64)>,
    last: Option<[f32; 3]>,
}

impl Feed {
    /// Starts a run's tape with the run-up already on it. Ends a run-out still going.
    pub fn begin(&mut self) -> Tape {
        self.trail = None;
        let tape = Tape::default();
        tape.with(|frames| frames.extend(self.pre.drain(..)));
        self.run = Some(tape.clone());
        self.recording = true;
        self.overflowed = 0;
        tape
    }

    /// Ends the run; its tape goes on taking frames for `trail` more ticks.
    pub fn finish(&mut self, trail: i64) {
        self.recording = false;
        if let Some(tape) = self.run.take().filter(|_| trail > 0) {
            self.trail = Some((tape, trail));
        }
        self.pre.clear();
    }

    pub fn discard(&mut self) {
        self.recording = false;
        self.run = None;
        self.overflowed = 0;
        self.pre.clear();
    }

    pub fn end_trail(&mut self) {
        self.trail = None;
    }

    pub fn trailing(&self) -> bool {
        self.trail.is_some()
    }

    /// Adds a frame to the run being recorded, up to the cap.
    pub fn capture(&mut self, frame: Frame) -> Fed {
        let mut fed = Fed::default();
        if let Some(tape) = self.run.as_ref().filter(|_| self.recording) {
            if tape.len() >= self.run_cap {
                fed.overflowed = self.overflowed == 0;
                self.overflowed += 1;
            } else {
                tape.push(frame);
            }
        }
        fed
    }

    /// One tick's frame, wherever it belongs now.
    pub fn feed(&mut self, mut frame: Frame) -> Fed {
        if self
            .last
            .is_some_and(|last| distance(frame.position, last) > self.teleport_distance)
        {
            frame.flags |= FLAG_TELEPORT;
        }
        self.last = Some(frame.position);
        if self.recording {
            return self.capture(frame);
        }
        if let Some((tape, left)) = &mut self.trail {
            tape.push(frame);
            *left -= 1;
            let trail_done = *left <= 0;
            if trail_done {
                self.trail = None;
            }
            return Fed {
                trail_done,
                overflowed: false,
            };
        }
        if self.pre_cap == 0 {
            self.pre.clear();
            return Fed::default();
        }
        self.pre.push_back(frame);
        while self.pre.len() > self.pre_cap {
            self.pre.pop_front();
        }
        Fed::default()
    }
}

fn quantise(value: f64, scale: f64) -> i64 {
    (value * scale).round() as i64
}

/// Godot's `wrapf(value, -180, 180)`.
fn wrap_degrees(value: f64) -> f64 {
    let wrapped = value - 360.0 * ((value + 180.0) / 360.0).floor();
    if wrapped == 180.0 || (wrapped - 180.0).abs() < (wrapped.abs() * 1e-5).max(1e-5) {
        return -180.0;
    }
    wrapped
}

/// The frame section of a DRP1 v2 replay: a keyframe first, after a teleport and past the delta
/// field's reach, 16-bit deltas in millimetres otherwise.
pub fn encode(frames: &[Frame]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames.len() * 12);
    let mut previous: Option<[i64; 3]> = None;
    for frame in frames {
        let at = frame
            .position
            .map(|v| quantise(f64::from(v), POSITION_SCALE));
        let delta = previous.map(|p| [at[0] - p[0], at[1] - p[1], at[2] - p[2]]);
        let small = delta
            .filter(|d| frame.flags & FLAG_TELEPORT == 0 && d.iter().all(|v| v.abs() <= MAX_DELTA));
        let mut flags = frame.flags;
        if small.is_none() {
            flags |= FLAG_KEYFRAME;
        }
        if frame.buttons != 0 {
            flags |= FLAG_BUTTONS;
        }
        out.push(flags as u8);
        match small {
            Some(d) => d.iter().for_each(|v| out.extend((*v as i16).to_le_bytes())),
            None => at
                .iter()
                .for_each(|v| out.extend((*v as i32).to_le_bytes())),
        }
        let yaw = quantise(wrap_degrees(frame.yaw), ANGLE_SCALE) as i16;
        let pitch = quantise(frame.pitch.clamp(-90.0, 90.0), ANGLE_SCALE) as i16;
        out.extend(yaw.to_le_bytes());
        out.extend(pitch.to_le_bytes());
        if frame.buttons != 0 {
            out.push(frame.buttons);
        }
        previous = Some(at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Frame {
        Frame {
            position: [x, 0.0, 0.0],
            yaw: 190.0,
            pitch: 0.0,
            flags: 0,
            buttons: 0,
        }
    }

    fn feed() -> Feed {
        Feed {
            teleport_distance: 4.0,
            pre_cap: 2,
            run_cap: 4,
            ..Default::default()
        }
    }

    #[test]
    fn run_up_run_and_run_out_share_a_tape() {
        let mut feed = feed();
        (0..3).for_each(|i| {
            feed.feed(at(i as f32));
        });
        let tape = feed.begin();
        assert_eq!(tape.len(), 2);
        feed.feed(at(3.0));
        feed.finish(2);
        assert_eq!(feed.feed(at(4.0)), Fed::default());
        assert!(feed.feed(at(5.0)).trail_done);
        assert!(!feed.trailing());
        feed.feed(at(6.0));
        assert_eq!(tape.len(), 5);
    }

    #[test]
    fn the_cap_is_told_once() {
        let mut feed = feed();
        feed.begin();
        let told: Vec<bool> = (0..6).map(|_| feed.feed(at(0.0)).overflowed).collect();
        assert_eq!(told, [false, false, false, false, true, false]);
        assert_eq!(feed.overflowed, 2);
    }

    #[test]
    fn a_jump_is_a_teleport_and_a_keyframe() {
        let mut feed = feed();
        let tape = feed.begin();
        feed.feed(at(0.0));
        feed.feed(at(1.0));
        feed.feed(at(30.0));
        let bytes = tape.with(|frames| encode(frames));
        assert_eq!(bytes.len(), 17 + 11 + 17);
        assert_eq!(bytes[0], 1);
        assert_eq!(bytes[17], 0);
        assert_eq!(&bytes[18..20], &1000i16.to_le_bytes());
        assert_eq!(bytes[28], (FLAG_TELEPORT | FLAG_KEYFRAME) as u8);
        assert_eq!(&bytes[13..15], &(-1700i16).to_le_bytes());
    }
}
