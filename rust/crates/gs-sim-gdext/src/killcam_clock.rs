//! gs-replay's killcam clock (`GSKillcam`): the wait for the frames after the kill, the slowed playhead, the banner's bar
//! and the `frame_drawn` signal, one call a drawn frame from a node of its own; and the kill view's half of a frame
//! (`GSKillViewPlayer`): the killer's eye between two samples, out as its signals. The script keeps the fields, starts a
//! replay and ends it.

use godot::classes::Node;
pub(crate) mod client;
mod crosshair;
use godot::prelude::*;

use crate::killcam_stage::GSSimKillcamRing;
use crate::names::{alive, names, read};
use crate::stock::Stock;

/// GSKillcam.State.
const IDLE: i64 = 0;
const WAITING: i64 = 1;
const PLAYING: i64 = 2;
/// A stalled stream holds the match's end no longer than this past `post_seconds`.
const STALLED: f64 = 0.5;
/// How much later a replay over its budget starts, a step at a time.
const LATER: f64 = 0.1;

/// A banner of a game's own shows the progress itself.
static BANNER: Stock = Stock::new("gs_killcam_banner.gd", &["set_progress"]);

names! {
    Keys {
        state, auto_process, buffer, banner, wait_for_frames, max_seconds, pre_seconds, post_seconds, slow_seconds,
        slow_scale, kill = "_kill", kill_time = "_kill_time", from = "_from", to = "_to", pos = "_pos",
        waited = "_waited", elapsed = "_elapsed", shown = "_shown", finish = "_finish", ring = "_ring", started,
        frame_drawn, set_progress, progress_bar, anchor_right, moment, view,
    }
}

/// How fast a replay runs around its kill.
struct Pace {
    kill: f64,
    around: f64,
    slow: f64,
}

impl Pace {
    fn of(cam: &Gd<Node>, k: &Keys, kill: f64) -> Pace {
        Pace {
            kill,
            around: read(cam, &k.slow_seconds),
            slow: read(cam, &k.slow_scale),
        }
    }

    fn at(&self, t: f64) -> f64 {
        if (t - self.kill).abs() <= self.around {
            self.slow
        } else {
            1.0
        }
    }

    /// Real seconds it takes to replay from `from` to `to`.
    fn wall(&self, from: f64, to: f64) -> f64 {
        let slow_from = from.max(self.kill - self.around);
        let slow_to = to.min(self.kill + self.around);
        let slowed = (slow_to - slow_from).max(0.0);
        (to - from - slowed) + slowed / self.slow
    }
}

/// `GSSimKillcam`: moves a `GSKillcam` on. Holds nothing of a replay, so a handler of its signals may call it again.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillcam {
    n: Keys,
}

#[godot_api]
impl GSSimKillcam {
    /// A node that moves [param cam] on every drawn frame while its `auto_process` is on; the caller adds it to the
    /// tree under it.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, cam: Gd<Node>) -> Gd<Node> {
        crate::calls::hit("GSSimKillcam.ticker");
        let mut made = GSSimKillcamTicker::new_alloc();
        made.bind_mut().of = Some((this, cam));
        made.upcast()
    }

    /// Moves [param cam] on by [param delta] real seconds.
    #[func]
    fn advance(&self, cam: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimKillcam.advance");
        self.on(cam, delta);
    }

    /// Starts [param cam] if its buffer holds enough, or gives up; else it waits on.
    #[func]
    fn try_start(&self, mut cam: Gd<Node>) {
        crate::calls::hit("GSSimKillcam.try_start");
        self.start(&mut cam);
    }

    /// The playback speed of [param cam] at replayed instant [param t].
    #[func]
    fn speed_at(&self, cam: Gd<Node>, t: f64) -> f64 {
        crate::calls::hit("GSSimKillcam.speed_at");
        let kill = read(&cam, &self.n.kill_time);
        Pace::of(&cam, &self.n, kill).at(t)
    }

    /// Real seconds [param cam] takes from [param from] to [param to] around [param kill].
    #[func]
    fn wall_seconds(&self, cam: Gd<Node>, from: f64, to: f64, kill: f64) -> f64 {
        crate::calls::hit("GSSimKillcam.wall_seconds");
        Pace::of(&cam, &self.n, kill).wall(from, to)
    }

    /// One replayed instant of a kill view, out as [param player]'s (a `GSKillViewPlayer`) signals `moment`, `state`
    /// and `view`.
    #[func]
    fn show(&self, sample: VarDictionary, mut player: Gd<Node>) {
        crate::calls::hit("GSSimKillcam.show");
        let time = sample.get("time").unwrap_or_else(|| 0.0.to_variant());
        player.emit_signal(&self.n.moment, &[time]);
        let Some(eye) = Eye::of(&sample) else {
            return;
        };
        player.emit_signal(&self.n.state, &[eye.aux.to_variant()]);
        let view = [
            eye.at.to_variant(),
            eye.fov.to_variant(),
            eye.cursor.to_variant(),
            eye.has_cursor.to_variant(),
        ];
        player.emit_signal(&self.n.view, &view);
    }

    /// The view at a killcam's sample: {transform, fov, cursor, has_cursor, aux}, {} without one.
    #[func]
    fn view_at(&self, sample: VarDictionary) -> VarDictionary {
        crate::calls::hit("GSSimKillcam.view_at");
        let mut out = VarDictionary::new();
        if let Some(eye) = Eye::of(&sample) {
            out.set("transform", eye.at);
            out.set("fov", eye.fov);
            out.set("cursor", eye.cursor);
            out.set("has_cursor", eye.has_cursor);
            out.set("aux", &eye.aux);
        }
        out
    }
}

impl GSSimKillcam {
    fn ring(&self, cam: &Gd<Node>) -> Option<Gd<GSSimKillcamRing>> {
        let buffer = alive::<Object>(cam, &self.n.buffer)?;
        alive::<GSSimKillcamRing>(&buffer, &self.n.ring)
    }

    fn on(&self, mut cam: Gd<Node>, delta: f64) {
        let k = &self.n;
        let elapsed = read::<f64>(&cam, &k.elapsed) + delta;
        cam.set(&k.elapsed, &elapsed.to_variant());
        match read::<i64>(&cam, &k.state) {
            WAITING => {
                let waited = read::<f64>(&cam, &k.waited) + delta;
                cam.set(&k.waited, &waited.to_variant());
                self.start(&mut cam);
            }
            PLAYING => {
                let shown = read::<f64>(&cam, &k.shown) + delta;
                cam.set(&k.shown, &shown.to_variant());
                let pace = Pace::of(&cam, k, read(&cam, &k.kill_time));
                let (from, to): (f64, f64) = (read(&cam, &k.from), read(&cam, &k.to));
                let pos: f64 = read(&cam, &k.pos);
                let pos = (pos + delta * pace.at(pos)).min(to);
                cam.set(&k.pos, &pos.to_variant());
                self.frame(&mut cam, pace.kill, (from, pos, to));
                let over = pos >= to || elapsed >= read(&cam, &k.max_seconds);
                // A handler of the frame may have skipped the rest already.
                if over && read::<i64>(&cam, &k.state) == PLAYING {
                    crate::replay::nodes::finish(&mut cam, false);
                }
            }
            _ => {}
        }
    }

    fn start(&self, cam: &mut Gd<Node>) {
        let k = &self.n;
        let Some(ring) = self.ring(cam) else {
            crate::replay::nodes::finish(cam, true);
            return;
        };
        let (oldest, newest) = {
            let ring = ring.bind();
            (ring.oldest(), ring.newest())
        };
        let kill: f64 = read(cam, &k.kill_time);
        let post: f64 = read(cam, &k.post_seconds);
        let wanted = kill + post;
        let left = read::<f64>(cam, &k.max_seconds) - read::<f64>(cam, &k.elapsed);
        let waits = read::<bool>(cam, &k.wait_for_frames) && newest < wanted;
        if waits && read::<f64>(cam, &k.waited) < post + STALLED && left > STALLED {
            return;
        }
        let pace = Pace::of(cam, k, kill);
        let to = wanted.min(newest);
        let mut from = (kill - read::<f64>(cam, &k.pre_seconds)).max(oldest);
        // Over budget, start later rather than cut the kill off.
        while from < kill && pace.wall(from, to) > left {
            from = (from + LATER).min(kill);
        }
        cam.set(&k.to, &to.to_variant());
        cam.set(&k.from, &from.to_variant());
        if to <= from || left <= 0.0 {
            crate::replay::nodes::finish(cam, true);
            return;
        }
        cam.set(&k.pos, &from.to_variant());
        cam.set(&k.state, &PLAYING.to_variant());
        let event = cam.get(&k.kill);
        cam.emit_signal(&k.started, &[event]);
        self.frame(cam, kill, (from, from, to));
    }

    /// Shows the instant `pos` of the span `from` to `to`: the banner's bar, then `frame_drawn`.
    fn frame(&self, cam: &mut Gd<Node>, kill: f64, (from, pos, to): (f64, f64, f64)) {
        let k = &self.n;
        let Some(ring) = self.ring(cam) else {
            return;
        };
        let mut sample = ring.bind().sample(pos);
        let progress = if to <= from {
            0.0
        } else {
            ((pos - from) / (to - from)).clamp(0.0, 1.0)
        };
        sample.set("kill_time", kill);
        sample.set("progress", progress);
        if let Some(mut banner) = alive::<Object>(cam, &k.banner) {
            if BANNER.own(&banner) != 0 {
                banner.call(&k.set_progress, &[progress.to_variant()]);
            } else if let Some(mut bar) = alive::<Object>(&banner, &k.progress_bar) {
                bar.set(&k.anchor_right, &progress.to_variant());
            }
        }
        cam.emit_signal(&k.frame_drawn, &[sample.to_variant()]);
    }
}

/// `GSSimKillcamTicker`: moves its killcam on every drawn frame, at the killcam's place in the tree.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimKillcamTicker {
    of: Option<(Gd<GSSimKillcam>, Gd<Node>)>,
}

#[godot_api]
impl INode for GSSimKillcamTicker {
    fn process(&mut self, delta: f64) {
        let Some((clock, cam)) = self.of.as_ref().filter(|(_, cam)| cam.is_instance_valid()) else {
            return;
        };
        let clock = clock.bind();
        let k = &clock.n;
        if read::<i64>(cam, &k.state) != IDLE && read::<bool>(cam, &k.auto_process) {
            clock.on(cam.clone(), delta);
        }
    }
}

/// The killer's eye between two samples of a kill view clip.
struct Eye {
    at: Transform3D,
    fov: f64,
    cursor: Vector2,
    has_cursor: bool,
    /// The earlier sample's: a held weapon does not blend.
    aux: PackedFloat32Array,
}

impl Eye {
    fn of(sample: &VarDictionary) -> Option<Eye> {
        let a: VarDictionary = part(sample, "a")?;
        let b: VarDictionary = part(sample, "b")?;
        let way: f64 = part(sample, "alpha")?;
        let turned = part::<Quaternion>(&a, "q")?.slerp(part(&b, "q")?, way as f32);
        let place = part::<Vector3>(&a, "p")?.lerp(part(&b, "p")?, way as f32);
        let (fov, fov_to): (f64, f64) = (part(&a, "fov")?, part(&b, "fov")?);
        let cursor: Vector2 = part(&a, "cur")?;
        Some(Eye {
            at: Transform3D::new(Basis::from_quaternion(turned), place),
            fov: fov + (fov_to - fov) * way,
            cursor: cursor.lerp(part(&b, "cur")?, way as f32),
            has_cursor: cursor.x >= 0.0,
            aux: part(&a, "aux")?,
        })
    }
}

fn part<T: FromGodot>(of: &VarDictionary, name: &str) -> Option<T> {
    of.get(name)?.try_to_relaxed().ok()
}
