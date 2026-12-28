//! The copies a client draws: a little behind the server, between the two states it knows on either side.

use crate::field::What;
use crate::net::{EVENTS, Head, MOVES, News, Reader, SNAPSHOT, State};
use gs_sim_math::{Quat, Vec3, quat_slerp};

#[derive(Clone, Copy, Debug)]
struct Sample {
    time: f64,
    at: Vec3,
    turn: Quat,
}

#[derive(Clone, Debug)]
struct Track {
    home: State,
    samples: Vec<Sample>,
    /// The time of the newest thing heard of it.
    heard: f64,
    gone: bool,
    burning: bool,
    /// It has to be drawn again.
    stirred: bool,
}

impl Track {
    fn new(home: State) -> Self {
        let mut track = Self {
            home,
            samples: Vec::new(),
            heard: f64::NEG_INFINITY,
            gone: false,
            burning: false,
            stirred: false,
        };
        track.go_home();
        track
    }

    fn go_home(&mut self) {
        self.samples.clear();
        self.samples.push(Sample {
            time: f64::NEG_INFINITY,
            at: self.home.at(),
            turn: self.home.turn(),
        });
        self.heard = f64::NEG_INFINITY;
        self.gone = self.home.gone();
        self.burning = false;
        self.stirred = true;
    }
}

/// How one prop is drawn now.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub at: Vec3,
    pub turn: Quat,
    pub gone: bool,
    pub burning: bool,
}

/// Every prop of a client.
#[derive(Clone, Debug)]
pub struct Glide {
    /// Seconds drawn behind the server.
    pub delay: f64,
    /// A prop not heard of for longer than this (s) stood still until the packet before.
    pub gap: f64,
    /// Further than this (m) in one step it is put there, not moved there.
    pub jump: f64,
    tracks: Vec<Track>,
    epoch: Option<u16>,
    local: f64,
    /// The server's clock less this one.
    offset: Option<f64>,
    shown: f64,
}

impl Default for Glide {
    fn default() -> Self {
        Self {
            delay: 0.1,
            gap: 0.15,
            jump: 6.0,
            tracks: Vec::new(),
            epoch: None,
            local: 0.0,
            offset: None,
            shown: f64::NEG_INFINITY,
        }
    }
}

impl Glide {
    pub fn add(&mut self, home: State) {
        self.tracks.push(Track::new(home));
    }

    pub fn reset(&mut self) {
        for track in &mut self.tracks {
            track.go_home();
        }
    }

    /// Takes a packet; what happened goes to `news`. False for one that is broken or of a round that is over.
    pub fn receive(&mut self, bytes: &[u8], news: &mut Vec<News>) -> bool {
        let Some((head, mut reader)) = Reader::new(bytes) else {
            return false;
        };
        if !matches!(head.kind, MOVES | SNAPSHOT | EVENTS) || !self.enter(head) {
            return false;
        }
        let time = f64::from(head.time) / 1000.0;
        self.tell_time(time);
        if head.kind == EVENTS {
            while let Some(n) = reader.news() {
                let Some(track) = self.tracks.get_mut(n.id) else {
                    continue;
                };
                track.stirred = true;
                if n.what == What::Ignited {
                    track.burning = true;
                } else {
                    track.gone = true;
                    track.heard = track.heard.max(time);
                }
                news.push(n);
            }
            return true;
        }
        while let Some((id, state)) = reader.state() {
            self.hear(id, time, state, head.kind == SNAPSHOT);
        }
        true
    }

    /// True when the packet is of this round and of these props; a newer round starts here.
    fn enter(&mut self, head: Head) -> bool {
        if head.props != self.tracks.len() as u16 {
            return false;
        }
        let ahead = self.epoch.map(|e| head.epoch.wrapping_sub(e));
        match ahead {
            Some(0) => true,
            Some(0x8000..) => false,
            Some(_) => {
                self.reset();
                self.epoch = Some(head.epoch);
                true
            }
            None => {
                self.epoch = Some(head.epoch);
                true
            }
        }
    }

    fn tell_time(&mut self, time: f64) {
        let offset = time - self.local;
        self.offset = Some(match self.offset {
            Some(have) if (have - offset).abs() < 0.5 => have + (offset - have) * 0.1,
            _ => {
                self.shown = f64::NEG_INFINITY;
                offset
            }
        });
    }

    fn hear(&mut self, id: usize, time: f64, state: State, at_once: bool) {
        let (gap, jump) = (self.gap, self.jump);
        let Some(track) = self.tracks.get_mut(id).filter(|t| time > t.heard) else {
            return;
        };
        let before = track.heard;
        track.heard = time;
        track.stirred = true;
        track.burning = state.burning();
        track.gone = state.gone();
        if track.gone {
            return;
        }
        let new = Sample {
            time,
            at: state.at(),
            turn: state.turn(),
        };
        let last = track.samples.last().copied();
        let far = last.is_some_and(|l| f64::from((l.at - new.at).length()) > jump);
        if at_once || far {
            track.samples.clear();
        } else if let Some(mut stood) = last.filter(|_| time - before > gap) {
            stood.time = time - gap.min(0.05);
            track.samples.push(stood);
        }
        track.samples.push(new);
    }

    /// Moves the clock on; `draw` gets every prop whose drawing changes.
    pub fn play(&mut self, delta: f64, mut draw: impl FnMut(usize, Pose)) {
        self.local += delta;
        let now = self.local + self.offset.unwrap_or_default() - self.delay;
        self.shown = self.shown.max(now);
        for (id, track) in self.tracks.iter_mut().enumerate() {
            if !track.stirred {
                continue;
            }
            let next = track.samples.partition_point(|s| s.time <= self.shown);
            if next > 1 {
                track.samples.drain(..next - 1);
            }
            let from = track.samples[0];
            let pose = match track.samples.get(1).filter(|_| from.time <= self.shown) {
                Some(to) if from.time.is_finite() => {
                    let share = ((self.shown - from.time) / (to.time - from.time)) as f32;
                    (
                        from.at + (to.at - from.at).scale(f64::from(share)),
                        quat_slerp(from.turn, to.turn, share),
                    )
                }
                _ => (from.at, from.turn),
            };
            track.stirred = track.samples.len() > 1 || from.time > self.shown;
            draw(
                id,
                Pose {
                    at: pose.0,
                    turn: pose.1,
                    gone: track.gone,
                    burning: track.burning,
                },
            );
        }
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
