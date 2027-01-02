//! What a frame does to a drawn player, shared by the games' present batches: the movement state read in one go, a
//! `GSHumanoidFigure` told how its player moves, and a `GSFxBeacon`'s step.

pub(crate) mod beacon;
pub(crate) mod crowd;
pub(crate) mod eye;
#[cfg(any(feature = "deathrun", feature = "buses"))]
pub(crate) mod replay;

use godot::classes::{Engine, Node};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

pub(crate) use beacon::advance;

/// `GSHumanoidFigure.AIM_LIMIT`.
const AIM_LIMIT: f64 = 1.15;
/// The longest step a figure is moved on by (`GSHumanoidFigure.frame_delta`).
const LONGEST: f64 = 0.1;

names!(StateKeys {
    columns = "_f",
    controller,
    pitch,
    state,
});

names!(FigureKeys {
    aim,
    aim_pitch,
    crouched,
    downed,
    driving,
    frame_delta,
    hold,
    motion = "_motion",
    on_floor,
    posed_frame = "_posed_frame",
    propped,
    seated,
    set_motion,
    speed,
    sprinting,
    vertical,
    view_pitch = "_view_pitch",
});

thread_local! {
    static STATE: StateKeys = StateKeys::default();
    static FIGURE: FigureKeys = FigureKeys::default();
}

const SET_MOTION: u32 = 1;
const FRAME_DELTA: u32 = 2;
static FIGURES: Stock = Stock::new("gs_humanoid_figure.gd", &["set_motion", "frame_delta"]);

/// The part of a `GSFpsState` a drawing needs.
#[derive(Clone, Copy, Default)]
pub(crate) struct Moving {
    pub position: Vector3,
    pub velocity: Vector3,
    pub grounded: bool,
    pub yaw: f64,
    pub pitch: f64,
    pub crouch: f64,
}

impl Moving {
    pub(crate) fn speed(&self) -> f64 {
        f64::from(Vector2::new(self.velocity.x, self.velocity.z).length())
    }
}

/// `state`'s columns (`gs_fps_state_columns.gd`): position 0-2, velocity 3-5, mode 9, yaw 12, crouch 30.
pub(crate) fn moving(state: &Gd<Object>) -> Moving {
    STATE.with(|k| {
        let columns = read::<PackedFloat64Array>(state, &k.columns);
        let f = columns.as_slice();
        let at = |i: usize| f.get(i).copied().unwrap_or(0.0);
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        let v = |i: usize| Vector3::new(at(i) as f32, at(i + 1) as f32, at(i + 2) as f32);
        Moving {
            position: v(0),
            velocity: v(3),
            #[allow(clippy::cast_possible_truncation)] // the mode is a small whole number
            grounded: at(9) as i64 == 0,
            yaw: at(12),
            pitch: read(state, &k.pitch),
            crouch: at(30),
        }
    })
}

/// `player.controller`.
pub(crate) fn controller(player: &Gd<Object>) -> Option<Gd<Object>> {
    STATE.with(|k| held(player, &k.controller))
}

/// `controller.state`.
pub(crate) fn state(controller: &Gd<Object>) -> Option<Gd<Object>> {
    STATE.with(|k| held(controller, &k.state))
}

/// What a figure is told of its player's movement.
pub(crate) struct Motion {
    pub speed: f64,
    pub vertical: f64,
    pub on_floor: bool,
    pub crouched: bool,
    pub downed: bool,
    pub seated: bool,
    pub aim: f64,
}

/// `GSHumanoidFigure.set_motion`: the figure keeps the one dictionary it is told in, so a frame builds none.
pub(crate) fn set_motion(figure: &mut Gd<Node>, m: &Motion) {
    FIGURE.with(|k| {
        let motion = crate::any_dict::element(&figure.get(&k.motion));
        // The clips' own default is a shared constant; the first motion gives the figure its own.
        let mut motion = if motion.is_read_only() {
            VarDictionary::new()
        } else {
            motion
        };
        motion.set(&k.speed, m.speed);
        motion.set(&k.vertical, m.vertical);
        motion.set(&k.on_floor, m.on_floor);
        motion.set(&k.crouched, m.crouched);
        motion.set(&k.downed, m.downed);
        motion.set(&k.seated, m.seated);
        motion.set(&k.aim, m.aim);
        if FIGURES.own(figure) & SET_MOTION != 0 {
            figure.call(&k.set_motion, &[motion.to_variant()]);
            return;
        }
        write(figure, &k.motion, motion);
        for (name, value) in [
            (&k.sprinting, false),
            (&k.downed, m.downed),
            (&k.propped, false),
            (&k.seated, m.seated),
            (&k.driving, false),
        ] {
            // The setters wake the figure's mind only on a change, so an unchanged one is not written at all.
            if read::<bool>(figure, name) != value {
                write(figure, name, value);
            }
        }
        let aim = if m.aim.is_finite() { m.aim } else { 0.0 };
        write(figure, &k.aim_pitch, aim.clamp(-AIM_LIMIT, AIM_LIMIT));
        write(figure, &k.view_pitch, aim);
    });
}

/// `GSHumanoidFigure.set_motion` with nothing but an aim, for a figure that measures its own movement (`auto_animate`).
#[cfg(all(feature = "buses", feature = "vehicle"))]
pub(crate) fn set_aim(figure: &mut Gd<Node>, aim: f64) {
    FIGURE.with(|k| {
        let mut motion = VarDictionary::new();
        motion.set(&k.aim, aim);
        if FIGURES.own(figure) & SET_MOTION != 0 {
            figure.call(&k.set_motion, &[motion.to_variant()]);
            return;
        }
        write(figure, &k.motion, motion);
        for name in [&k.sprinting, &k.downed, &k.propped, &k.seated, &k.driving] {
            if read::<bool>(figure, name) {
                write(figure, name, false);
            }
        }
        let aim = if aim.is_finite() { aim } else { 0.0 };
        write(figure, &k.aim_pitch, aim.clamp(-AIM_LIMIT, AIM_LIMIT));
        write(figure, &k.view_pitch, aim);
    });
}

/// `GSHumanoidFigure.frame_delta`: the game time since the figure was last posed.
pub(crate) fn frame_delta(figure: &mut Gd<Node>) -> f64 {
    FIGURE.with(|k| {
        if FIGURES.own(figure) & FRAME_DELTA != 0 {
            return figure
                .call(&k.frame_delta, &[])
                .try_to_relaxed()
                .unwrap_or(0.0);
        }
        #[allow(clippy::cast_possible_wrap)] // a frame count
        let now = Engine::singleton().get_process_frames() as i64;
        let last = figure
            .get(&k.posed_frame)
            .try_to_relaxed::<i64>()
            .unwrap_or(-1);
        write(figure, &k.posed_frame, now);
        if last < 0 || !figure.is_inside_tree() {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)] // a frame count
        let frames = (now - last) as f64;
        (figure.get_process_delta_time() * frames).clamp(0.0, LONGEST)
    })
}

/// Sets what the hand holds (`GSHumanoidFigure.Hold`) when it changed.
pub(crate) fn set_hold(figure: &mut Gd<Node>, kind: i64) {
    FIGURE.with(|k| {
        if read::<i64>(figure, &k.hold) != kind {
            write(figure, &k.hold, kind);
        }
    });
}

/// The figures one frame animates, as `GSHumanoidFigureBatch.animate_all` takes them.
#[derive(Default)]
pub(crate) struct Posed {
    pub figures: VarArray,
    pub speeds: PackedFloat64Array,
    pub deltas: PackedFloat64Array,
}

impl Posed {
    pub(crate) fn add(&mut self, figure: &Gd<Node>, speed: f64, delta: f64) {
        self.figures.push(&figure.to_variant());
        self.speeds.push(speed);
        self.deltas.push(delta);
    }
}
