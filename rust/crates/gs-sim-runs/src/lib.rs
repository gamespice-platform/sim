//! Timed runs, a tick at a time, for every player at once.
//!
//! Almost every tick of a run changes nothing but counters. [`Book::tick`] decides that per player and
//! commits such a quiet tick whole, replay frame included. A tick on which anything is announced (a zone
//! entered or left, a run started, stopped or finished, a stage crossed) is loud: the row is left exactly
//! as it was and the caller, which owns the signals and the rules a host overrides, runs that one itself.

mod book;
mod tape;

pub use book::{Book, Input, Role, Row, Status, Told, ZoneRow, distance, length};
pub use tape::{
    FLAG_BUTTONS, FLAG_GROUNDED, FLAG_KEYFRAME, FLAG_TELEPORT, Fed, Feed, Frame, Tape, encode,
};
