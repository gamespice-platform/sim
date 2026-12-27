//! One row a player: the counters of their run, and whether a tick may be taken without a word.

use std::sync::{Arc, Mutex, PoisonError};

use gs_sim_zones::Zone;

use crate::tape::{FLAG_GROUNDED, Fed, Feed, Frame};

/// Godot's `Vector3.length`, in single precision and its order.
pub fn length(v: [f32; 3]) -> f64 {
    f64::from((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt())
}

pub fn distance(a: [f32; 3], b: [f32; 3]) -> f64 {
    length([b[0] - a[0], b[1] - a[1], b[2] - a[2]])
}

/// What a zone does to a run. Everything else a zone may be only matters when it is entered or left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Other,
    Start,
    End,
    Stage,
    Stop,
    Validator,
}

impl Role {
    pub fn of(code: i64) -> Self {
        match code {
            1 => Self::Start,
            2 => Self::End,
            3 => Self::Stage,
            4 => Self::Stop,
            5 => Self::Validator,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ZoneRow {
    pub id: i64,
    pub role: Role,
    pub track: i64,
    pub number: i64,
    pub shape: Zone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Running,
    Paused,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    /// Taken here. A detached row keeps its numbers until its owner has read them.
    pub attached: bool,
    pub status: Status,
    pub track: i64,
    pub ticks: i64,
    pub paused_ticks: i64,
    pub max_speed: f64,
    pub speed_sum: f64,
    /// Ticks of the pause going on, and the seconds a style allows (0 for no limit).
    pub pause_ticks: i64,
    pub maximum_pause: f64,
    pub ground_ticks: i64,
    pub last_ground_streak: i64,
    pub expect_teleport: i64,
    /// 0 for off.
    pub teleport_stop: f64,
    pub was_in_start: bool,
    pub processed: i64,
    /// Seconds a tick, on the timer and on the run, and the run's scale and offsets.
    pub timer_interval: f64,
    pub run_interval: f64,
    pub time_scale: f64,
    pub offset: f64,
    /// Stop as soon as the run is slower than this. Infinite for never.
    pub best_time: f64,
    /// Ticks until the owner is asked again anyway, to read its rules afresh. 0 for never.
    pub refresh: i64,
    /// Zone ids the player is in, ascending; stages split and validators passed.
    pub inside: Vec<i64>,
    pub splits: Vec<i64>,
    pub validated: Vec<i64>,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub grounded: bool,
    pub alive: bool,
    pub buttons: i64,
    pub feed: Option<Arc<Mutex<Feed>>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub alive: bool,
    /// The replay flags of the tick, grounded among them.
    pub flags: i64,
    pub buttons: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    Quiet,
    /// Taken, but the recorder has something to say.
    Fed(Fed),
    /// Not taken: the owner runs this tick itself.
    Loud,
}

impl Row {
    fn active(&self) -> bool {
        self.status != Status::Idle
    }

    fn time_after(&self, ticks: i64) -> f64 {
        ((ticks as f64 + self.offset) * self.run_interval * self.time_scale).max(0.0)
    }

    /// Whether this tick would announce anything, or needs a rule only the owner knows.
    fn is_loud(&self, zones: &[ZoneRow], input: &Input) -> bool {
        if !self.attached || self.refresh == 1 {
            return true;
        }
        let running = self.status == Status::Running;
        let mut known = self.inside.iter();
        let mut in_start = false;
        for zone in zones.iter().filter(|z| z.shape.contains(input.position)) {
            if known.next() != Some(&zone.id) {
                return true;
            }
            if zone.track != self.track {
                continue;
            }
            let loud = match zone.role {
                Role::Start => {
                    in_start = true;
                    self.active()
                }
                Role::End => running,
                Role::Stage => running && zone.number > 0 && !self.splits.contains(&zone.number),
                Role::Stop => self.active(),
                Role::Validator => self.active() && !self.validated.contains(&zone.number),
                Role::Other => false,
            };
            if loud {
                return true;
            }
        }
        if known.next().is_some() || self.was_in_start != (in_start && input.alive) {
            return true;
        }
        let jumped = self.teleport_stop > 0.0
            && self.expect_teleport <= 0
            && distance(input.position, self.position) > self.teleport_stop;
        match self.status {
            Status::Idle => false,
            _ if !input.alive || jumped => true,
            Status::Running => self.time_after(self.ticks + 1) > self.best_time,
            Status::Paused => {
                self.maximum_pause > 0.0
                    && (self.pause_ticks + 1) as f64 * self.timer_interval > self.maximum_pause
            }
        }
    }

    fn take(&mut self, input: &Input) {
        self.processed += 1;
        self.refresh = (self.refresh - 1).max(0);
        self.grounded = input.flags & FLAG_GROUNDED != 0;
        if self.grounded {
            self.ground_ticks += 1;
        } else {
            if self.ground_ticks > 0 {
                self.last_ground_streak = self.ground_ticks;
            }
            self.ground_ticks = 0;
        }
        self.expect_teleport = (self.expect_teleport - 1).max(0);
        match self.status {
            Status::Idle => {}
            Status::Running => {
                let speed = length(input.velocity);
                self.ticks += 1;
                self.max_speed = self.max_speed.max(speed);
                self.speed_sum += speed;
            }
            Status::Paused => {
                self.pause_ticks += 1;
                self.paused_ticks += 1;
            }
        }
        self.position = input.position;
        self.velocity = input.velocity;
        self.alive = input.alive;
        self.buttons = input.buttons;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Book {
    /// In ascending id order, which is the order a player's `inside` is kept in.
    pub zones: Vec<ZoneRow>,
    pub rows: Vec<Row>,
}

impl Book {
    /// Forgets the zones and lets go of every row, whose numbers stay readable.
    pub fn reset(&mut self) {
        self.zones.clear();
        self.rows.iter_mut().for_each(|row| row.attached = false);
    }

    /// One player's tick: taken whole, its replay frame too when `record`, or not touched at all.
    pub fn tick(&mut self, slot: usize, input: &Input, record: bool) -> Told {
        let Some(row) = self.rows.get_mut(slot) else {
            return Told::Loud;
        };
        if row.is_loud(&self.zones, input) {
            return Told::Loud;
        }
        row.take(input);
        let Some(feed) = row.feed.as_ref().filter(|_| record) else {
            return Told::Quiet;
        };
        let fed = feed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .feed(Frame {
                position: input.position,
                yaw: input.yaw,
                pitch: input.pitch,
                flags: input.flags,
                buttons: input.buttons as u8,
            });
        if fed == Fed::default() {
            Told::Quiet
        } else {
            Told::Fed(fed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(id: i64, role: Role, from: f32) -> ZoneRow {
        ZoneRow {
            id,
            role,
            track: 0,
            number: id,
            shape: Zone::Box {
                from: [from, -1.0, -1.0],
                to: [from + 2.0, 1.0, 1.0],
            },
        }
    }

    fn book(row: Row) -> Book {
        Book {
            zones: vec![
                zone(1, Role::Start, 0.0),
                zone(2, Role::Stage, 10.0),
                zone(3, Role::End, 20.0),
                zone(4, Role::Validator, 30.0),
            ],
            rows: vec![Row {
                attached: true,
                alive: true,
                timer_interval: 0.01,
                run_interval: 0.01,
                time_scale: 1.0,
                best_time: f64::INFINITY,
                ..row
            }],
        }
    }

    fn at(x: f32) -> Input {
        Input {
            position: [x, 0.0, 0.0],
            velocity: [3.0, 0.0, 4.0],
            alive: true,
            flags: FLAG_GROUNDED,
            ..Default::default()
        }
    }

    fn running() -> Row {
        Row {
            status: Status::Running,
            ..Default::default()
        }
    }

    #[test]
    fn open_ground_is_counted() {
        let mut book = book(running());
        assert_eq!(book.tick(0, &at(5.0), true), Told::Quiet);
        assert_eq!(book.tick(0, &at(6.0), true), Told::Quiet);
        let row = &book.rows[0];
        assert_eq!((row.ticks, row.ground_ticks, row.processed), (2, 2, 2));
        assert_eq!((row.max_speed, row.speed_sum), (5.0, 10.0));
        assert_eq!(row.position, [6.0, 0.0, 0.0]);
    }

    #[test]
    fn a_loud_tick_leaves_the_row_alone() {
        let mut book = book(running());
        for x in [1.0, 11.0, 21.0, 31.0] {
            assert_eq!(book.tick(0, &at(x), true), Told::Loud);
        }
        let dead = Input {
            alive: false,
            ..at(5.0)
        };
        assert_eq!(book.tick(0, &dead, true), Told::Loud);
        assert_eq!(book.rows[0].processed, 0);
        assert_eq!(book.tick(7, &at(5.0), true), Told::Loud);
    }

    #[test]
    fn standing_in_a_known_zone_is_quiet() {
        let mut start = book(Row {
            inside: vec![1],
            was_in_start: true,
            ..Default::default()
        });
        assert_eq!(start.tick(0, &at(1.0), false), Told::Quiet);
        assert_eq!(start.tick(0, &at(5.0), false), Told::Loud);
        let mut stage = book(Row {
            inside: vec![2],
            splits: vec![2],
            ..running()
        });
        assert_eq!(stage.tick(0, &at(11.0), false), Told::Quiet);
        stage.rows[0].splits.clear();
        assert_eq!(stage.tick(0, &at(11.0), false), Told::Loud);
    }

    #[test]
    fn a_jump_a_long_pause_and_a_lost_best_are_loud() {
        let mut jump = book(Row {
            teleport_stop: 4.0,
            expect_teleport: 1,
            ..running()
        });
        assert_eq!(jump.tick(0, &at(5.0), false), Told::Quiet);
        assert_eq!(jump.tick(0, &at(16.0), false), Told::Loud);
        let mut pause = book(Row {
            status: Status::Paused,
            maximum_pause: 0.025,
            ..Default::default()
        });
        assert_eq!(pause.tick(0, &at(5.0), false), Told::Quiet);
        assert_eq!(pause.tick(0, &at(5.0), false), Told::Quiet);
        assert_eq!(pause.tick(0, &at(5.0), false), Told::Loud);
        assert_eq!(pause.rows[0].paused_ticks, 2);
        let mut best = book(running());
        best.rows[0].best_time = 0.015;
        assert_eq!(best.tick(0, &at(5.0), false), Told::Quiet);
        assert_eq!(best.tick(0, &at(5.0), false), Told::Loud);
    }

    #[test]
    fn the_owner_is_asked_again_on_its_interval() {
        let mut book = book(Row {
            refresh: 3,
            ..running()
        });
        let told: Vec<Told> = (0..3).map(|_| book.tick(0, &at(5.0), false)).collect();
        assert_eq!(told, [Told::Quiet, Told::Quiet, Told::Loud]);
    }
}
