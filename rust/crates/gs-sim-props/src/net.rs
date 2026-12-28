//! The wire: which props moved since they were last sent ([`Sender`]), a joiner's snapshot, and what happened.
//!
//! A packet is its kind, the round's epoch, how many props the map has, the server's clock in milliseconds and its rows.
//! The count keeps a packet of the map before a live edit away from the rows after it. A moved prop is 14 to 16
//! bytes: a millimetre position in three 24 bit numbers and its turn in 32 bits. The moves may be lost, so a prop that
//! came to rest is sent a few times more and every moved one comes round again.

use crate::field::What;
use std::sync::atomic::{AtomicU16, Ordering};

use gs_sim_math::{Quat, Vec3, quat_normalized};

pub const MOVES: u8 = 1;
pub const SNAPSHOT: u8 = 2;
pub const EVENTS: u8 = 3;

const GONE: u8 = 1;
const BURNING: u8 = 2;
/// Bytes of the longest row, a five byte index included.
const ROW: usize = 5 + 1 + 9 + 4;
const HEAD: usize = 9;

/// Every list of props and every round of one gets its own, and a later one is always ahead: a server that builds its
/// props again would else count from the start, and its clients take it for a round long over.
static EPOCHS: AtomicU16 = AtomicU16::new(0);

fn next_epoch() -> u16 {
    EPOCHS.fetch_add(1, Ordering::Relaxed)
}

/// A prop as the wire has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    at: [i32; 3],
    turn: u32,
    flags: u8,
}

impl State {
    pub fn new(at: Vec3, turn: Quat, gone: bool, burning: bool) -> Self {
        let mm = |x: f32| {
            (f64::from(x) * 1000.0)
                .round()
                .clamp(-8_388_608.0, 8_388_607.0) as i32
        };
        Self {
            at: [mm(at.x), mm(at.y), mm(at.z)],
            turn: squeeze(turn),
            flags: flags(gone, burning),
        }
    }

    /// The same place, gone or burning or not.
    pub fn flag(&mut self, gone: bool, burning: bool) {
        self.flags = flags(gone, burning);
    }

    pub fn at(&self) -> Vec3 {
        let m = |x: i32| (f64::from(x) / 1000.0) as f32;
        Vec3::new(m(self.at[0]), m(self.at[1]), m(self.at[2]))
    }

    pub fn turn(&self) -> Quat {
        unsqueeze(self.turn)
    }

    pub fn gone(&self) -> bool {
        self.flags & GONE != 0
    }

    pub fn burning(&self) -> bool {
        self.flags & BURNING != 0
    }
}

fn flags(gone: bool, burning: bool) -> u8 {
    (if gone { GONE } else { 0 }) | (if burning { BURNING } else { 0 })
}

/// The three smaller parts of a unit turn in ten bits each, and which one is missing.
fn squeeze(q: Quat) -> u32 {
    let q = quat_normalized(q);
    let mut big = 0;
    for i in 1..4 {
        if q[i].abs() > q[big].abs() {
            big = i;
        }
    }
    let sign = if q[big] < 0.0 { -1.0 } else { 1.0 };
    let mut bits = big as u32;
    for (i, part) in q.iter().enumerate() {
        if i != big {
            let share = (f64::from(part * sign) * std::f64::consts::SQRT_2).clamp(-1.0, 1.0);
            bits = (bits << 10) | ((share * 511.0).round() as i32 + 511) as u32;
        }
    }
    bits
}

fn unsqueeze(bits: u32) -> Quat {
    let big = (bits >> 30) as usize;
    let mut q = [0.0_f32; 4];
    let mut shift = 20;
    let mut rest = 1.0_f64;
    for (i, part) in q.iter_mut().enumerate() {
        if i != big {
            let ten = (bits >> shift) & 1023;
            let x = (f64::from(ten) - 511.0) / 511.0 * std::f64::consts::FRAC_1_SQRT_2;
            *part = x as f32;
            rest -= x * x;
            shift -= 10;
        }
    }
    q[big] = rest.max(0.0).sqrt() as f32;
    quat_normalized(q)
}

/// Something that happened, as a client hears it.
#[derive(Clone, Copy, Debug)]
pub struct News {
    pub what: What,
    pub id: usize,
    pub at: Vec3,
    pub along: Vec3,
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub kind: u8,
    pub epoch: u16,
    /// How many props the sender has.
    pub props: u16,
    /// Milliseconds of the server's clock.
    pub time: u32,
}

fn head(out: &mut Vec<u8>, head: Head) {
    out.push(head.kind);
    out.extend_from_slice(&head.epoch.to_le_bytes());
    out.extend_from_slice(&head.props.to_le_bytes());
    out.extend_from_slice(&head.time.to_le_bytes());
}

fn put_index(out: &mut Vec<u8>, mut n: u32) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_state(out: &mut Vec<u8>, id: usize, state: &State) {
    put_index(out, id as u32);
    out.push(state.flags);
    if state.gone() {
        return;
    }
    for x in state.at {
        out.extend_from_slice(&x.to_le_bytes()[..3]);
    }
    out.extend_from_slice(&state.turn.to_le_bytes());
}

#[derive(Clone, Copy, Debug, Default)]
struct Line {
    home: State,
    sent: State,
    /// Times it is still sent though nothing changed.
    again: u8,
}

/// What the clients were last told, a row a prop.
#[derive(Clone, Debug)]
pub struct Sender {
    pub epoch: u16,
    /// Times a prop that came to rest is sent again.
    pub repeats: u8,
    /// Props that are not where the map has them, sent again in every packet, in turn.
    pub refresh: usize,
    lines: Vec<Line>,
    next: usize,
    next_refresh: usize,
}

impl Default for Sender {
    fn default() -> Self {
        Self {
            epoch: next_epoch(),
            repeats: 3,
            refresh: 2,
            lines: Vec::new(),
            next: 0,
            next_refresh: 0,
        }
    }
}

impl Sender {
    /// Adds a prop where the map has it.
    pub fn add(&mut self, home: State) {
        self.lines.push(Line {
            home,
            sent: home,
            again: 0,
        });
    }

    /// A new round: everything is home, and the clients put it there when they see the epoch.
    pub fn reset(&mut self) {
        self.epoch = next_epoch();
        for line in &mut self.lines {
            line.sent = line.home;
            line.again = 0;
        }
        // So that a round in which nothing moves is heard of too.
        if let Some(line) = self.lines.first_mut() {
            line.again = self.repeats.max(1);
        }
    }

    /// The props that moved since they were last sent, at most `max_bytes` of them (0 is no limit); the rest go
    /// first next time. Empty when nothing moved.
    pub fn moves(&mut self, time: u32, now: &[State], max_bytes: usize, out: &mut Vec<u8>) {
        out.clear();
        let count = self.lines.len().min(now.len());
        if count == 0 {
            return;
        }
        head(
            out,
            Head {
                kind: MOVES,
                epoch: self.epoch,
                props: self.lines.len() as u16,
                time,
            },
        );
        let full = |out: &Vec<u8>| max_bytes > 0 && out.len() + ROW > max_bytes.max(HEAD + ROW);
        let from = self.next % count;
        for id in (from..count).chain(0..from) {
            let line = &mut self.lines[id];
            let moved = line.sent != now[id];
            if !moved && line.again == 0 {
                continue;
            }
            if full(out) {
                self.next = id;
                break;
            }
            line.again = if moved { self.repeats } else { line.again - 1 };
            line.sent = now[id];
            put_state(out, id, &now[id]);
        }
        let mut left = self.refresh;
        for step in 0..count {
            let id = (self.next_refresh + step) % count;
            if left == 0 || full(out) {
                break;
            }
            if now[id] != self.lines[id].home {
                left -= 1;
                put_state(out, id, &now[id]);
                self.next_refresh = id + 1;
            }
        }
        if out.len() == HEAD {
            out.clear();
        }
    }

    /// Everything that is not where the map has it, for somebody who joins.
    pub fn snapshot(&self, time: u32, now: &[State], out: &mut Vec<u8>) {
        out.clear();
        head(
            out,
            Head {
                kind: SNAPSHOT,
                epoch: self.epoch,
                props: self.lines.len() as u16,
                time,
            },
        );
        for (id, (line, state)) in self.lines.iter().zip(now).enumerate() {
            if line.home != *state {
                put_state(out, id, state);
            }
        }
    }

    /// What happened, for a channel that loses nothing.
    pub fn events(&self, time: u32, news: &[News], out: &mut Vec<u8>) {
        out.clear();
        if news.is_empty() {
            return;
        }
        head(
            out,
            Head {
                kind: EVENTS,
                epoch: self.epoch,
                props: self.lines.len() as u16,
                time,
            },
        );
        for n in news {
            put_index(out, n.id as u32);
            out.push(match n.what {
                What::Broke => 0,
                What::Exploded => 1,
                What::Ignited => 2,
                What::Lost => 3,
            });
            for x in [n.at.x, n.at.y, n.at.z] {
                out.extend_from_slice(&x.to_le_bytes());
            }
            for x in [n.along.x, n.along.y, n.along.z] {
                out.push((x.clamp(-1.0, 1.0) * 127.0) as i8 as u8);
            }
            out.extend_from_slice(&n.seed.to_le_bytes());
        }
    }
}

/// Reads a packet somebody sent, so nothing in it is trusted.
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<(Head, Self)> {
        let mut reader = Self { rest: bytes };
        let [kind] = reader.take()?;
        let head = Head {
            kind,
            epoch: u16::from_le_bytes(reader.take()?),
            props: u16::from_le_bytes(reader.take()?),
            time: u32::from_le_bytes(reader.take()?),
        };
        Some((head, reader))
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (part, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        Some(*part)
    }

    fn index(&mut self) -> Option<usize> {
        let mut n = 0_u32;
        for shift in [0, 7, 14, 21, 28] {
            let [byte] = self.take()?;
            n |= u32::from(byte & 127) << shift;
            if byte < 128 {
                return Some(n as usize);
            }
        }
        None
    }

    /// The next prop of a [`MOVES`] or [`SNAPSHOT`] packet.
    pub fn state(&mut self) -> Option<(usize, State)> {
        let id = self.index()?;
        let [flags] = self.take()?;
        let mut state = State {
            flags,
            ..State::default()
        };
        if !state.gone() {
            for x in &mut state.at {
                let [a, b, c] = self.take()?;
                *x = i32::from_le_bytes([0, a, b, c]) >> 8;
            }
            state.turn = u32::from_le_bytes(self.take()?);
        }
        Some((id, state))
    }

    /// The next of an [`EVENTS`] packet.
    pub fn news(&mut self) -> Option<News> {
        loop {
            let news = self.any_news()?;
            if news.at.x.is_finite() && news.at.y.is_finite() && news.at.z.is_finite() {
                return Some(news);
            }
        }
    }

    fn any_news(&mut self) -> Option<News> {
        let id = self.index()?;
        let [what] = self.take()?;
        let what = match what {
            0 => What::Broke,
            1 => What::Exploded,
            2 => What::Ignited,
            _ => What::Lost,
        };
        let mut at = [0.0_f32; 3];
        for x in &mut at {
            *x = f32::from_le_bytes(self.take()?);
        }
        let along: [u8; 3] = self.take()?;
        let along = along.map(|x| f32::from(x as i8) / 127.0);
        let seed = u32::from_le_bytes(self.take()?);
        let at = Vec3::new(at[0], at[1], at[2]);
        Some(News {
            what,
            id,
            at,
            along: Vec3::new(along[0], along[1], along[2]),
            seed,
        })
    }
}
