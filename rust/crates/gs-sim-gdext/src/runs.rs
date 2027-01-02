//! Timed runs for every player at once (`gs_sim_runs`): `GSSimRunBook` takes the tick,
//! `GSSimRunFeed` is one player's recorder and `GSSimRunTape` a replay's frames. gs-timer's
//! The manager dispatches the quiet batch and the individual turns that cross a boundary.

#[path = "timer_port/book.rs"]
pub(crate) mod manager;
#[path = "timer_port/transition.rs"]
mod transition;
#[path = "timer_port/turn.rs"]
mod turn;

use std::sync::{Arc, Mutex, PoisonError};

use godot::prelude::*;
use gs_sim_runs::{Book, Fed, Feed, Frame, Input, Role, Row, Status, Tape, Told, ZoneRow};
use gs_sim_zones::Zone;

use crate::zones::v3;

const FED_TRAIL_DONE: i64 = 1;
const FED_OVERFLOWED: i64 = 2;
/// The flags a caller may set: ducked, jumped and teleported. Grounded is the tick's own.
const CALLER_FLAGS: i64 = 4 | 8 | 16;

fn frame(position: Vector3, yaw: f64, pitch: f64, flags: i64, buttons: i64) -> Frame {
    Frame {
        position: v3(position),
        yaw,
        pitch,
        flags,
        buttons: buttons as u8,
    }
}

fn told(fed: Fed) -> i64 {
    i64::from(fed.trail_done) * FED_TRAIL_DONE + i64::from(fed.overflowed) * FED_OVERFLOWED
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRunTape {
    tape: Tape,
}

#[godot_api]
impl GSSimRunTape {
    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimRunTape.size");
        self.tape.len() as i64
    }

    #[func]
    fn push(&self, position: Vector3, yaw: f64, pitch: f64, flags: i64, buttons: i64) {
        crate::calls::hit("GSSimRunTape.push");
        self.tape.push(frame(position, yaw, pitch, flags, buttons));
    }

    /// Every frame's position from `first` on.
    #[func]
    fn positions(&self, first: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimRunTape.positions");
        self.tape.with(|frames| {
            frames
                .iter()
                .skip(first.max(0) as usize)
                .map(|f| Vector3::from_array(f.position))
                .collect()
        })
    }

    /// Yaw and pitch, two a frame.
    #[func]
    fn angles(&self, first: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRunTape.angles");
        self.tape.with(|frames| {
            frames
                .iter()
                .skip(first.max(0) as usize)
                .flat_map(|f| [f.yaw, f.pitch])
                .collect()
        })
    }

    /// Flags and buttons, two a frame.
    #[func]
    fn marks(&self, first: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimRunTape.marks");
        self.tape.with(|frames| {
            frames
                .iter()
                .skip(first.max(0) as usize)
                .flat_map(|f| [f.flags, i64::from(f.buttons)])
                .collect()
        })
    }

    /// The frame section of the replay file.
    #[func]
    fn encode(&self) -> PackedByteArray {
        crate::calls::hit("GSSimRunTape.encode");
        PackedByteArray::from(self.tape.with(|frames| gs_sim_runs::encode(frames)))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRunFeed {
    feed: Arc<Mutex<Feed>>,
}

impl GSSimRunFeed {
    fn with<R>(&self, act: impl FnOnce(&mut Feed) -> R) -> R {
        act(&mut self.feed.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[godot_api]
impl GSSimRunFeed {
    /// Metres a tick that mark a teleport, and the most frames of run-up and of a run.
    #[func]
    fn limits(&self, teleport_distance: f64, pre_roll: i64, run: i64) {
        crate::calls::hit("GSSimRunFeed.limits");
        self.with(|feed| {
            feed.teleport_distance = teleport_distance;
            feed.pre_cap = pre_roll.max(0) as usize;
            feed.run_cap = run.max(0) as usize;
        });
    }

    #[func]
    fn begin(&self) -> Gd<GSSimRunTape> {
        crate::calls::hit("GSSimRunFeed.begin");
        let tape = self.with(Feed::begin);
        Gd::from_object(GSSimRunTape { tape })
    }

    #[func]
    fn finish(&self, trail: i64) {
        crate::calls::hit("GSSimRunFeed.finish");
        self.with(|feed| feed.finish(trail));
    }

    #[func]
    fn discard(&self) {
        crate::calls::hit("GSSimRunFeed.discard");
        self.with(Feed::discard);
    }

    #[func]
    fn end_trail(&self) {
        crate::calls::hit("GSSimRunFeed.end_trail");
        self.with(Feed::end_trail);
    }

    #[func]
    fn is_trailing(&self) -> bool {
        crate::calls::hit("GSSimRunFeed.is_trailing");
        self.with(|feed| feed.trailing())
    }

    #[func]
    fn set_recording(&self, on: bool) {
        crate::calls::hit("GSSimRunFeed.set_recording");
        self.with(|feed| feed.recording = on);
    }

    #[func]
    fn overflowed(&self) -> i64 {
        crate::calls::hit("GSSimRunFeed.overflowed");
        self.with(|feed| feed.overflowed)
    }

    /// One tick's frame. Bit 0: the run-out is complete. Bit 1: the first frame past the cap.
    #[func]
    pub(crate) fn feed(
        &self,
        position: Vector3,
        yaw: f64,
        pitch: f64,
        flags: i64,
        buttons: i64,
    ) -> i64 {
        crate::calls::hit("GSSimRunFeed.feed");
        let frame = frame(position, yaw, pitch, flags, buttons);
        told(self.with(|feed| feed.feed(frame)))
    }

    /// A frame for the run being recorded only, answered like `feed`.
    #[func]
    fn capture(&self, position: Vector3, yaw: f64, pitch: f64, flags: i64, buttons: i64) -> i64 {
        crate::calls::hit("GSSimRunFeed.capture");
        let frame = frame(position, yaw, pitch, flags, buttons);
        told(self.with(|feed| feed.capture(frame)))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRunBook {
    book: Book,
    free: Vec<usize>,
    fed: PackedInt64Array,
}

impl GSSimRunBook {
    fn row(&self, slot: i64) -> Option<&Row> {
        usize::try_from(slot)
            .ok()
            .and_then(|slot| self.book.rows.get(slot))
    }

    fn row_mut(&mut self, slot: i64) -> Option<&mut Row> {
        usize::try_from(slot)
            .ok()
            .and_then(|slot| self.book.rows.get_mut(slot))
    }

    fn add(&mut self, id: i64, role: i64, track: i64, number: i64, shape: Zone) {
        self.book.zones.push(ZoneRow {
            id,
            role: Role::of(role),
            track,
            number,
            shape,
        });
    }
}

#[godot_api]
impl GSSimRunBook {
    /// Forgets the zones and detaches every row.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimRunBook.reset");
        self.book.reset();
    }

    /// Zones go in by ascending id. `role`: 1 start, 2 end, 3 stage, 4 stop, 5 validator, 0 anything else.
    #[func]
    fn add_box(&mut self, id: i64, role: i64, track: i64, number: i64, from: Vector3, to: Vector3) {
        crate::calls::hit("GSSimRunBook.add_box");
        let shape = Zone::Box {
            from: v3(from),
            to: v3(to),
        };
        self.add(id, role, track, number, shape);
    }

    #[func]
    fn add_sphere(
        &mut self,
        id: i64,
        role: i64,
        track: i64,
        number: i64,
        centre: Vector3,
        radius: f64,
    ) {
        crate::calls::hit("GSSimRunBook.add_sphere");
        let shape = Zone::Sphere {
            centre: v3(centre),
            radius,
        };
        self.add(id, role, track, number, shape);
    }

    /// A row for a player, detached until `attach`.
    #[func]
    pub(crate) fn open(&mut self) -> i64 {
        crate::calls::hit("GSSimRunBook.open");
        let slot = self.free.pop().unwrap_or(self.book.rows.len());
        if slot == self.book.rows.len() {
            self.book.rows.push(Row::default());
        }
        slot as i64
    }

    #[func]
    fn close(&mut self, slot: i64) {
        crate::calls::hit("GSSimRunBook.close");
        if let Some(row) = self.row_mut(slot) {
            *row = Row::default();
            if !self.free.contains(&(slot as usize)) {
                self.free.push(slot as usize);
            }
        }
    }

    /// The recorder a row's frames go to.
    #[func]
    pub(crate) fn set_feed(&mut self, slot: i64, feed: Option<Gd<GSSimRunFeed>>) {
        crate::calls::hit("GSSimRunBook.set_feed");
        if let Some(row) = self.row_mut(slot) {
            row.feed = feed.map(|feed| feed.bind().feed.clone());
        }
    }

    /// Hands a player's run and timer over. `ints`: status (0 idle, 1 running, 2 paused), track,
    /// ticks, paused ticks, ticks of this pause, ground ticks, last ground streak, expected-teleport
    /// ticks, was in the start zone, ticks processed, ticks until asked again (0 never). `floats`:
    /// highest speed, speed sum, pause allowance, teleport stop distance, the timer's and the run's
    /// tick interval, time scale, summed offset in ticks, time to beat. False when a row is short.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attach(
        &mut self,
        slot: i64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        inside: PackedInt64Array,
        splits: PackedInt64Array,
        validated: PackedInt64Array,
        previous: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimRunBook.attach");
        let (
            &[
                status,
                track,
                ticks,
                paused_ticks,
                pause_ticks,
                ground_ticks,
                streak,
                expect,
                was_in_start,
                processed,
                refresh,
            ],
            &[
                max_speed,
                speed_sum,
                maximum_pause,
                teleport_stop,
                timer_interval,
                run_interval,
                time_scale,
                offset,
                best_time,
            ],
        ) = (ints.as_slice(), floats.as_slice())
        else {
            return false;
        };
        let Some(row) = self.row_mut(slot) else {
            return false;
        };
        *row = Row {
            attached: true,
            status: match status {
                1 => Status::Running,
                2 => Status::Paused,
                _ => Status::Idle,
            },
            track,
            ticks,
            paused_ticks,
            max_speed,
            speed_sum,
            pause_ticks,
            maximum_pause,
            ground_ticks,
            last_ground_streak: streak,
            expect_teleport: expect,
            teleport_stop,
            was_in_start: was_in_start != 0,
            processed,
            timer_interval,
            run_interval,
            time_scale,
            offset,
            best_time,
            refresh,
            inside: inside.to_vec(),
            splits: splits.to_vec(),
            validated: validated.to_vec(),
            position: v3(previous),
            feed: row.feed.take(),
            ..Row::default()
        };
        row.inside.sort_unstable();
        true
    }

    /// Lets go of a row. Its numbers stay readable until it is attached again.
    #[func]
    pub(crate) fn detach(&mut self, slot: i64) {
        crate::calls::hit("GSSimRunBook.detach");
        if let Some(row) = self.row_mut(slot) {
            row.attached = false;
        }
    }

    /// Ticks, paused ticks, ticks of this pause, ground ticks, last ground streak,
    /// expected-teleport ticks, ticks processed, grounded, alive, buttons.
    #[func]
    pub(crate) fn counts(&self, slot: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimRunBook.counts");
        self.row(slot).map_or_else(PackedInt64Array::new, |row| {
            PackedInt64Array::from([
                row.ticks,
                row.paused_ticks,
                row.pause_ticks,
                row.ground_ticks,
                row.last_ground_streak,
                row.expect_teleport,
                row.processed,
                i64::from(row.grounded),
                i64::from(row.alive),
                row.buttons,
            ])
        })
    }

    /// The highest speed and the sum of all of them.
    #[func]
    pub(crate) fn speeds(&self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRunBook.speeds");
        self.row(slot).map_or_else(PackedFloat64Array::new, |row| {
            PackedFloat64Array::from([row.max_speed, row.speed_sum])
        })
    }

    /// The last tick's position and velocity.
    #[func]
    pub(crate) fn motion(&self, slot: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimRunBook.motion");
        self.row(slot).map_or_else(PackedVector3Array::new, |row| {
            [row.position, row.velocity]
                .into_iter()
                .map(Vector3::from_array)
                .collect()
        })
    }

    /// One tick for every player given. `angles`: yaw and pitch, two a player. `states`: bit 0 grounded, bit 1 alive. Answers the indices
    /// it left alone, for the caller to run itself, replay frame included.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick(
        &mut self,
        slots: PackedInt64Array,
        positions: PackedVector3Array,
        velocities: PackedVector3Array,
        angles: PackedFloat64Array,
        states: PackedByteArray,
        replay_flags: PackedInt64Array,
        buttons: PackedInt64Array,
        record: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRunBook.tick");
        let mut loud = PackedInt64Array::new();
        self.fed.clear();
        for (index, &slot) in slots.as_slice().iter().enumerate() {
            let (Some(&position), Some(&velocity), Some(&[yaw, pitch]), Some(&state)) = (
                positions.as_slice().get(index),
                velocities.as_slice().get(index),
                angles.as_slice().as_chunks::<2>().0.get(index),
                states.as_slice().get(index),
            ) else {
                loud.push(index as i64);
                continue;
            };
            let caller = replay_flags.as_slice().get(index).copied().unwrap_or(0);
            let input = Input {
                position: v3(position),
                velocity: v3(velocity),
                yaw,
                pitch,
                alive: state & 2 != 0,
                flags: (caller & CALLER_FLAGS)
                    | (i64::from(state & 1) * gs_sim_runs::FLAG_GROUNDED),
                buttons: buttons.as_slice().get(index).copied().unwrap_or(0),
            };
            let slot = usize::try_from(slot).unwrap_or(usize::MAX);
            match self.book.tick(slot, &input, record) {
                Told::Quiet => {}
                Told::Loud => loud.push(index as i64),
                Told::Fed(fed) => {
                    self.fed.push(index as i64);
                    self.fed.push(told(fed));
                }
            }
        }
        loud
    }

    /// The last tick's recorder news, two a player: the index and what `GSSimRunFeed.feed` answers.
    #[func]
    pub(crate) fn fed(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimRunBook.fed");
        self.fed.clone()
    }
}
