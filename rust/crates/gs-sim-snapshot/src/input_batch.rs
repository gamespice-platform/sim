//! A client's input packet: every command once in the history, then each tick's batch in
//! `GSNetInput.write_batch`'s format: the last few commands again, with the taps no packet may
//! lose in front. A command's own fields arrive already written (its body, as bits), so a resend
//! is a copy. The rules are game-fatal-contact's `FcNetBridge.encode_input`.

use std::collections::VecDeque;

use crate::Writer;

/// Most commands one batch carries: four bits of count (`GSNetInput.BATCH_MAX`).
pub const BATCH_MAX: usize = 15;
/// Commands kept, as `GSNetInput.Buffer.capacity`.
pub const CAPACITY: usize = 120;

const DELTA_MAX: f64 = 0.5;
const DELTA_MASK: f64 = 4095.0;

/// One command as the batch carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub tick: i64,
    pub delta: f64,
    /// The trigger is down.
    pub attack: bool,
    pub body: Vec<u8>,
    /// Bits of `body` in use.
    pub bits: usize,
}

/// What a batch may carry.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Commands a packet carries, its own included.
    pub copies: usize,
    /// Most older taps in front of them.
    pub taps: usize,
    /// Ticks after its own a tap is still worth sending.
    pub window: i64,
}

/// The commands of one client, ordered by tick.
#[derive(Debug, Default)]
pub struct InputBatch {
    history: VecDeque<Command>,
    taps: VecDeque<Command>,
}

impl InputBatch {
    /// Records a command. A tick already held keeps its first one.
    pub fn push(&mut self, command: Command) {
        let at = self.history.partition_point(|c| c.tick < command.tick);
        if self.history.get(at).is_some_and(|c| c.tick == command.tick) {
            return;
        }
        self.history.insert(at, command);
        while self.history.len() > CAPACITY {
            self.history.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.history.clear();
        self.taps.clear();
    }

    /// The packet for `command`: recorded commands before it that are `oldest` or newer (older
    /// ones are acknowledged, and dropped here), `command` last.
    pub fn encode(&mut self, command: &Command, oldest: i64, limits: Limits) -> Vec<u8> {
        while self.history.front().is_some_and(|c| c.tick < oldest) {
            self.history.pop_front();
        }
        let end = self.history.partition_point(|c| c.tick < command.tick);
        let start = end.saturating_sub(limits.copies.saturating_sub(1));
        self.note_tap(command, end.checked_sub(1).filter(|&i| i >= start));

        while let Some(tap) = self.taps.front()
            && command.tick - tap.tick >= limits.window
        {
            self.taps.pop_front();
        }
        let first = if start < end {
            self.history[start].tick
        } else {
            command.tick
        };
        let front: Vec<&Command> = self.taps.iter().filter(|t| t.tick < first).collect();
        let mut batch = front[front.len().saturating_sub(limits.taps)..].to_vec();
        batch.extend(self.history.range(start..end));
        batch.push(command);
        write_batch(&batch[batch.len().saturating_sub(BATCH_MAX)..])
    }

    /// Keeps `command` when the trigger went down on it; `before` is the copy ahead of it.
    fn note_tap(&mut self, command: &Command, before: Option<usize>) {
        if !command.attack || self.taps.back().is_some_and(|t| t.tick >= command.tick) {
            return;
        }
        if before
            .map(|i| &self.history[i])
            .is_some_and(|c| c.attack && c.tick == command.tick - 1)
        {
            return;
        }
        self.taps.push_back(command.clone());
    }
}

fn write_batch(batch: &[&Command]) -> Vec<u8> {
    let mut w = Writer::new();
    w.write_bits(batch.len() as i64, 4);
    let mut previous = -1;
    for command in batch {
        if previous < 0 {
            w.write_bits(command.tick, 32);
        } else {
            w.write_varint((command.tick - previous).max(1));
        }
        previous = command.tick;
        let normalised = (command.delta / DELTA_MAX).clamp(0.0, 1.0);
        w.write_bits((normalised * DELTA_MASK).round() as i64, 12);
        write_body(&mut w, command);
    }
    w.bytes
}

fn write_body(w: &mut Writer, command: &Command) {
    let mut left = command.bits.min(command.body.len() * 8);
    for chunk in command.body.chunks(8) {
        let mut word = [0u8; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        let take = left.min(64);
        w.write_bits(i64::from_le_bytes(word), take as i64);
        left -= take;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reader;

    const LIMITS: Limits = Limits {
        copies: 5,
        taps: 10,
        window: 16,
    };

    /// An 11-bit body holding the tick, so a copy shows which command it is.
    fn command(tick: i64, attack: bool) -> Command {
        let mut w = Writer::new();
        w.write_bits(tick, 11);
        Command {
            tick,
            delta: 1.0 / 64.0,
            attack,
            body: w.bytes,
            bits: 11,
        }
    }

    fn ticks(bytes: &[u8]) -> Vec<i64> {
        let mut r = Reader::new(bytes);
        let mut out: Vec<i64> = Vec::new();
        for _ in 0..r.read_bits(4) {
            let tick = match out.last() {
                None => r.read_bits(32),
                Some(last) => last + r.read_bits(8),
            };
            assert_eq!(r.read_bits(12), 128, "delta");
            assert_eq!(r.read_bits(11), tick, "body");
            out.push(tick);
        }
        assert!(!r.exhausted);
        assert!(r.end - r.bit_pos < 8);
        out
    }

    fn step(batch: &mut InputBatch, tick: i64, attack: bool) -> Vec<i64> {
        batch.push(command(tick, attack));
        ticks(&batch.encode(&command(tick, attack), 0, LIMITS))
    }

    #[test]
    fn a_packet_carries_the_last_commands_and_its_own() {
        let mut batch = InputBatch::default();
        assert_eq!(step(&mut batch, 100, false), [100]);
        for tick in 101..108 {
            step(&mut batch, tick, false);
        }
        assert_eq!(step(&mut batch, 108, false), [104, 105, 106, 107, 108]);
        // Encoded before it was recorded: the same packet.
        let packet = batch.encode(&command(109, false), 0, LIMITS);
        assert_eq!(ticks(&packet), [105, 106, 107, 108, 109]);
    }

    #[test]
    fn acknowledged_commands_are_not_sent_again() {
        let mut batch = InputBatch::default();
        for tick in 1..=6 {
            batch.push(command(tick, false));
        }
        let packet = batch.encode(&command(6, false), 5, LIMITS);
        assert_eq!(ticks(&packet), [5, 6]);
        let packet = batch.encode(&command(7, false), 7, LIMITS);
        assert_eq!(ticks(&packet), [7]);
    }

    #[test]
    fn a_tap_stays_in_front_until_the_window_passes() {
        let mut batch = InputBatch::default();
        for tick in 1..10 {
            step(&mut batch, tick, false);
        }
        // Held for three ticks: only the first is the tap.
        for tick in 10..13 {
            step(&mut batch, tick, true);
        }
        for tick in 13..15 {
            step(&mut batch, tick, false);
        }
        assert_eq!(step(&mut batch, 15, false), [10, 11, 12, 13, 14, 15]);
        for tick in 16..25 {
            step(&mut batch, tick, false);
        }
        assert_eq!(step(&mut batch, 25, false), [10, 21, 22, 23, 24, 25]);
        assert_eq!(step(&mut batch, 26, false), [22, 23, 24, 25, 26]);
    }

    #[test]
    fn no_more_than_the_newest_taps_and_fifteen_commands() {
        let mut batch = InputBatch::default();
        let wide = Limits {
            window: 1000,
            ..LIMITS
        };
        let mut packet = Vec::new();
        for tick in 1..=60 {
            batch.push(command(tick, tick % 2 == 0));
            packet = batch.encode(&command(tick, tick % 2 == 0), 0, wide);
        }
        let sent = ticks(&packet);
        assert_eq!(sent.len(), BATCH_MAX);
        assert_eq!(sent[..3], [36, 38, 40]);
        assert_eq!(sent[9..], [54, 56, 57, 58, 59, 60]);
    }

    #[test]
    fn a_long_body_is_copied_to_the_bit() {
        let mut w = Writer::new();
        for i in 0..19 {
            w.write_bits(i * 37, 9);
        }
        let long = Command {
            tick: 3,
            delta: 9.0,
            attack: false,
            bits: w.bit_length(),
            body: w.bytes,
        };
        let bytes = InputBatch::default().encode(&long, 0, LIMITS);
        let mut r = Reader::new(&bytes);
        assert_eq!((r.read_bits(4), r.read_bits(32)), (1, 3));
        assert_eq!(r.read_bits(12), 4095);
        for i in 0..19 {
            assert_eq!(r.read_bits(9), (i * 37) & 511);
        }
    }
}
