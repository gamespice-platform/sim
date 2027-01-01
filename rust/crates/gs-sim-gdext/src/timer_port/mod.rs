//! `GSSimGhost`: gs-timer's replay playback. The frames are read off the `GSTimerReplay` once and
//! stay here; a rendered frame is one call for the clock and one for the pose.

mod hud;
pub(crate) mod playback;
mod zone;
use godot::builtin::AnyArray;
use godot::prelude::*;

/// `GSTimerReplay.FLAG_TELEPORT`.
const TELEPORT: i64 = 1 << 4;

#[derive(Clone, Copy)]
struct Frame {
    position: Vector3,
    yaw: f64,
    pitch: f64,
    flags: i64,
    buttons: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGhost {
    frames: Vec<Frame>,
    /// The replay the frames were read from.
    of: Option<InstanceId>,
}

fn number(value: &Variant) -> f64 {
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|v| v as f64))
        .unwrap_or(0.0)
}

impl GSSimGhost {
    /// Reads [param replay]'s frames when it is another one or has grown.
    fn read(&mut self, replay: &Gd<Object>) {
        // A typed array of frames is not a `VarArray`; its own `slice` is asked, typed or not.
        let value = replay.get("frames");
        let Ok(frames) = value.try_to::<AnyArray>() else {
            return;
        };
        if self.of == Some(replay.instance_id()) && self.frames.len() == frames.len() {
            return;
        }
        self.of = Some(replay.instance_id());
        self.frames = frames
            .iter_shared()
            .filter_map(|f| f.try_to::<Gd<Object>>().ok())
            .map(|f| Frame {
                position: f.get("position").try_to().unwrap_or_default(),
                yaw: number(&f.get("yaw")),
                pitch: number(&f.get("pitch")),
                flags: f.get("flags").try_to_relaxed().unwrap_or(0),
                buttons: f.get("buttons").try_to_relaxed().unwrap_or(0),
            })
            .collect();
    }

    /// The pose at [param seconds], blended between frames but never across a teleport.
    fn pose(&self, tick_rate: i64, seconds: f64) -> Option<Frame> {
        let &last = self.frames.last()?;
        let exact = seconds * tick_rate as f64;
        let index = exact.floor();
        if index < 0.0 {
            return Some(self.frames[0]);
        }
        if index as usize >= self.frames.len() - 1 {
            return Some(last);
        }
        let a = self.frames[index as usize];
        let b = self.frames[index as usize + 1];
        let t = if b.flags & TELEPORT != 0 {
            0.0
        } else {
            exact - index
        };
        // The short way round: 179 and -179 degrees are two apart.
        let turn = (b.yaw - a.yaw + 180.0).rem_euclid(360.0) - 180.0;
        Some(Frame {
            position: a.position.lerp(b.position, t as f32),
            yaw: a.yaw + turn * t,
            pitch: a.pitch + (b.pitch - a.pitch) * t,
            flags: a.flags,
            buttons: 0,
        })
    }
}

/// [param time] moved on by [param step] on a run of [param total] seconds, and whether it still plays: an end stops it
/// unless it loops.
fn moved(time: f64, step: f64, total: f64, looping: bool) -> (f64, bool) {
    let time = time + step;
    if total <= 0.0 || (0.0..=total).contains(&time) {
        return (time, true);
    }
    if !looping {
        return (time.clamp(0.0, total), false);
    }
    let over = time % total;
    (if time > total { over } else { total + over }, true)
}

#[godot_api]
impl GSSimGhost {
    /// [param time] moved on by [param step] on a run of [param total] seconds: `[time, 1]`, or
    /// `[time, 0]` where an end stopped it.
    #[func]
    fn advance(&self, time: f64, step: f64, total: f64, looping: bool) -> PackedFloat64Array {
        crate::calls::hit("GSSimGhost.advance");
        let (time, playing) = moved(time, step, total, looping);
        PackedFloat64Array::from(&[time, f64::from(u8::from(playing))][..])
    }

    /// Writes the pose at [param seconds] into [param out] (a `GSTimerReplay.Frame`), blended
    /// between frames but never across a teleport. False when the replay has no frames.
    #[func]
    fn sample(
        &mut self,
        replay: Gd<Object>,
        tick_rate: i64,
        seconds: f64,
        mut out: Gd<Object>,
    ) -> bool {
        crate::calls::hit("GSSimGhost.sample");
        self.read(&replay);
        let Some(pose) = self.pose(tick_rate, seconds) else {
            return false;
        };
        out.set("position", &pose.position.to_variant());
        out.set("yaw", &pose.yaw.to_variant());
        out.set("pitch", &pose.pitch.to_variant());
        out.set("flags", &pose.flags.to_variant());
        out.set("buttons", &pose.buttons.to_variant());
        true
    }
}
