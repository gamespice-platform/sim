//! A plain armed figure's whole step in one call: its mind, last frame's limits undone, its clip (on the pool), the
//! overlay and the body's sway, its arms and its feet, all from what its slot keeps. The script arms a figure whose step
//! needs none of its own hooks ([`GSSimFigureSteps::frame_arm`]) and passes only what no setter tells. A figure whose mind
//! wants another state, clip or side answers with that mind alone, before a bone is touched: the script goes on from there
//! with its own passes, so the mind is stepped once either way. Drawing only.

use godot::prelude::*;
use gs_sim_figure::floor_plan::TOLD_ROW;

use crate::clip_batch::Job;
use crate::clips::GSSimClipPlayer;
use crate::figure_batch::MIND_ROW;
use crate::figure_held::{self as held, FRAME, TOLD};
use crate::figure_overlay::GSSimFigureOverlay;
use crate::figure_rig::NONE;
use crate::figure_steps::GSSimFigureSteps;
use crate::secondary::GSSimSecondary;

/// What the script passes a figure: slot, delta, speed, the mind's bits, distance, its flags, aim pitch, the grip solved
/// last, the game's grip, the lift, the lift before this step, the flight's drop and the hips' side turn.
pub(crate) const ROW: usize = 17;
/// What it is answered: the kind, the mind, the clip's rate, the rig, the legs' twist and side turn, the plan, the drop
/// and whether the turn limit turned the chest after the arms were solved.
pub(crate) const OUT: usize = 1 + MIND_ROW + 1 + TOLD + 5;
/// What [`GSSimFigureSteps::frame_arm`] is told, in the order [`Frame`] reads it.
const ARM: usize = 19;

/// The kinds of answer: nothing was stepped, only the mind was, or all was.
const NOTHING: f64 = 0.0;
const MINDED: f64 = 1.0;
pub(crate) const DRAWN: f64 = 2.0;

pub(crate) const SEEN: i64 = 1;
pub(crate) const EXPLICIT: i64 = 2;
pub(crate) const GIVEN: i64 = 4;
pub(crate) const BEFORE: i64 = 8;
pub(crate) const LANDING: i64 = 16;

/// The mind's own bits that leave a plain step, and its backward stride.
const STOP: i64 = 1;
const BACKWARD: i64 = 16;

/// `GSHumanoidSideStep`'s turn, in degrees and seconds.
const ENTER: f64 = 50.0;
const EXIT: f64 = 35.0;
const YAW: f64 = 45.0;
const SECONDS: f64 = 0.15;

/// The motion Dictionary's keys, made once.
struct Keys {
    velocity: StringName,
    vertical: StringName,
    on_floor: StringName,
    wall_running: StringName,
}

/// What an armed figure's step is made from, until a setting, its state or its clip changes.
pub(crate) struct Frame {
    keys: Keys,
    pub(crate) clips: Gd<GSSimClipPlayer>,
    pub(crate) clip: StringName,
    table: Vec<f32>,
    pub(crate) overlay: Option<(Gd<GSSimFigureOverlay>, i64)>,
    sway: Option<Gd<GSSimSecondary>>,
    sway_bones: PackedInt32Array,
    state: f64,
    wants: f64,
    side: f64,
    sides: i64,
    near: f64,
    pub(crate) far: f64,
    range: f64,
    max_rate: f64,
    span: f64,
    limb_turn: f64,
    leg_turn: f64,
    arm_turn: f64,
    pop: f64,
    pop_most: f64,
    gain: f64,
    /// A one-shot over the next step in the idle hands' place: source, time, weight and gain.
    pub(crate) over: Option<(i64, f64, f64, f64)>,
    /// What `crowd` checks it against; none keeps it on the script.
    pub(crate) crowd: Option<crate::figure_crowd::Crowd>,
    /// The figure's `GSHumanoidBlend`, stepped here once [method GSSimFigureSteps.frame_ease] gave it.
    pub(crate) ease: Option<Gd<Object>>,
    up: [f64; 3],
    plan: i64,
}

/// One figure between the passes of [`GSSimFigureSteps::frames`].
struct Work {
    at: usize,
    frame: Frame,
    row: [f64; ROW],
    mind: [f64; MIND_ROW],
    velocity: Vector3,
    twist: f64,
    turn: f64,
}

impl Frame {
    /// The side the hips take for a travel of `off` radians, as `GSHumanoidSideStep.choose`.
    fn side_for(&self, travel: f64) -> f64 {
        let side = if travel > 0.0 {
            1.0
        } else if travel < 0.0 {
            -1.0
        } else {
            0.0
        };
        let from = if self.side == side { EXIT } else { ENTER };
        let has = if side > 0.0 { 1 } else { 2 };
        if travel.abs() >= from.to_radians() && self.sides & has != 0 {
            side
        } else {
            0.0
        }
    }

    /// Whether what the mind decided is the step this was armed for.
    fn keeps(&self, mind: &[f64; MIND_ROW]) -> bool {
        mind[0] == self.state
            && mind[9] == self.wants
            && mind[1] as i64 & STOP == 0
            && self.side_for(mind[7]) == self.side
    }
}

pub(crate) fn toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + (to - from).signum() * by
    }
}

fn told<T: FromGodot>(motion: &AnyDictionary, key: &StringName) -> Option<T> {
    motion.get(key).and_then(|v| v.try_to().ok())
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    /// Arms the figure in [param slot] for [method frames]: its clip player and [param clip] with its stride [param table]
    /// (empty off a stride), the overlay's object and the instance id of the clip it holds at 0 s (0 for none), the sway
    /// and its bones, and [param numbers]: the state and clip the mind must want, the hips' side and which sides have a
    /// clip (1 left, 2 right), the near, far and support distances, the stride's most rate and span, the limbs' turn, the
    /// clip's own turn a metre a second and the arms' turn (radians a second, 0 and -1 for none), the overlay's pop
    /// (radians a second, below 0 for no limit), the most of one frame and its gain, the way up in the skeleton's space and
    /// the plan's bits that only the clip and the settings decide. False with no bound body, mind or hold.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn frame_arm(
        &mut self,
        slot: i32,
        clips: Option<Gd<GSSimClipPlayer>>,
        clip: StringName,
        table: PackedFloat32Array,
        overlay: Option<Gd<GSSimFigureOverlay>>,
        source: i64,
        sway: Option<Gd<GSSimSecondary>>,
        sway_bones: PackedInt32Array,
        numbers: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimFigureSteps.frame_arm");
        let (Some(clips), Ok(n)) = (clips, <[f64; ARM]>::try_from(numbers.as_slice())) else {
            return false;
        };
        let Some(figure) = self.figure(slot) else {
            return false;
        };
        figure.frame = None;
        let bound = figure.bones.as_ref().is_some_and(|b| b.limits.is_some());
        if !bound || figure.mind.is_none() || figure.held.is_none() {
            return false;
        }
        figure.frame = Some(Frame {
            keys: Keys {
                velocity: "velocity".into(),
                vertical: "vertical".into(),
                on_floor: "on_floor".into(),
                wall_running: "wall_running".into(),
            },
            clips,
            clip,
            table: table.to_vec(),
            overlay: overlay.map(|o| (o, source)),
            over: None,
            crowd: None,
            ease: None,
            sway,
            sway_bones,
            state: n[0],
            wants: n[1],
            side: n[2],
            sides: n[3] as i64,
            near: n[4],
            far: n[5],
            range: n[6],
            max_rate: n[7],
            span: n[8],
            limb_turn: n[9],
            leg_turn: n[10],
            arm_turn: n[11],
            pop: n[12],
            pop_most: n[13],
            gain: n[14],
            up: [n[15], n[16], n[17]],
            plan: n[18] as i64,
        });
        true
    }

    /// Forgets what [method frame_arm] told of [param slot].
    #[func]
    fn frame_drop(&mut self, slot: i32) {
        crate::calls::hit("GSSimFigureSteps.frame_drop");
        if let Some(figure) = self.figure(slot) {
            figure.frame = None;
        }
    }

    /// Gives [param slot]'s armed frame the figure's stock `GSHumanoidBlend`, so a step also eases out of a clip cut.
    /// False when the slot is not armed.
    #[func]
    fn frame_ease(&mut self, slot: i32, blend: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimFigureSteps.frame_ease");
        let Some(frame) = self.figure(slot).and_then(|f| f.frame.as_mut()) else {
            return false;
        };
        frame.ease = blend;
        frame.ease.is_some()
    }

    /// Plays [param source] at [param t] over the next step of the armed [param slot] instead of the idle hands: a
    /// flinch, whose clip the overlay was told. False when the slot is not armed with an overlay.
    #[func]
    fn frame_over(&mut self, slot: i32, source: i64, t: f64, weight: f64, gain: f64) -> bool {
        crate::calls::hit("GSSimFigureSteps.frame_over");
        let Some(frame) = self.figure(slot).and_then(|f| f.frame.as_mut()) else {
            return false;
        };
        if frame.overlay.is_none() {
            return false;
        }
        frame.over = Some((source, t, weight, gain));
        true
    }

    /// The whole step of every armed figure in [param rows] (`ROW` numbers each), the clips on up to [param threads]
    /// threads. Answers `OUT` numbers a figure: the kind (0 nothing was stepped, 1 only the mind, 2 all of it and its
    /// entries counted), the row of [method minds], the clip's rate (NaN when it was left), the row of [method rigs], the
    /// legs' twist and side turn, and the plan, the drop and whether the chest was turned under the arms.
    #[func]
    fn frames(&mut self, rows: PackedFloat64Array, threads: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.frames");
        let out = self.frames_run(rows.as_slice().as_chunks::<ROW>().0, threads);
        PackedFloat64Array::from(out.as_flattened())
    }
}

impl GSSimFigureSteps {
    /// Steps armed figures whole, a `ROW` in and an `OUT` back each.
    pub(crate) fn frames_run(&mut self, rows: &[[f64; ROW]], threads: i64) -> Vec<[f64; OUT]> {
        let mut out = vec![[NOTHING; OUT]; rows.len()];
        let mut works = Vec::with_capacity(rows.len());
        for (at, row) in rows.iter().enumerate() {
            if let Some(work) = self.frame_mind(at, row, &mut out[at]) {
                works.push(work);
            }
        }
        let mut jobs: Vec<Job> = Vec::with_capacity(works.len());
        let mut whose: Vec<usize> = Vec::with_capacity(works.len());
        for (i, work) in works.iter_mut().enumerate() {
            self.frame_restore(work.row[0] as i32);
            if let Some(job) = work.clip_job() {
                jobs.push(job);
                whose.push(i);
            }
        }
        crate::pool::each(&mut jobs, threads.max(0) as usize, Job::run);
        for work in &works {
            out[work.at][1 + MIND_ROW] = f64::NAN;
        }
        for (job, i) in jobs.into_iter().zip(whose) {
            let work = &mut works[i];
            out[work.at][1 + MIND_ROW] = job.matched;
            work.frame.clips.bind_mut().put_job(job.player);
        }
        for mut work in works {
            let slot = work.row[0] as i32;
            let at = work.at;
            self.frame_pose(&mut work, &mut out[at]);
            if let Some(figure) = self.figure(slot) {
                figure.row.shut();
                figure.frame = Some(work.frame);
            }
        }
        out
    }
}

impl Work {
    fn clip_job(&mut self) -> Option<Job> {
        let clips = &mut self.frame.clips;
        clips.bind_mut().scale(self.mind[10] as f32);
        let (player, set, clip) = clips.bind_mut().take_job(&self.frame.clip)?;
        let speed = if self.velocity.is_finite() {
            self.mind[8]
        } else {
            self.row[2]
        };
        let back = if self.mind[1] as i64 & BACKWARD != 0 {
            -1.0
        } else {
            1.0
        };
        Some(Job {
            player,
            set,
            clip,
            table: self.frame.table.clone(),
            gait: gs_sim_clips::stride::Gait {
                speed,
                dt: self.row[1],
                back,
                max_rate: self.frame.max_rate,
                span: self.frame.span,
            },
            matched: f64::NAN,
        })
    }
}

impl GSSimFigureSteps {
    /// One figure's mind, and its work when it is still the step it was armed for.
    fn frame_mind(&mut self, at: usize, row: &[f64; ROW], out: &mut [f64; OUT]) -> Option<Work> {
        let slot = row[0] as i32;
        let figure = self.figure(slot)?;
        let motion = figure.mind.as_ref()?.motion.clone();
        let frame = figure.frame.take()?;
        let plain = told(&motion, &frame.keys.on_floor).unwrap_or(true)
            && !told(&motion, &frame.keys.wall_running).unwrap_or(false);
        let armless = figure.held.as_ref().is_none_or(|held| !held.has_arm());
        let mind = self.think_one(&[row[0], row[1], row[2], row[3]])?;
        out[0] = MINDED;
        out[1..=MIND_ROW].copy_from_slice(&mind);
        // An arm the hold was not told of is drawn by the script, near enough to be seen.
        let scripted = armless && mind[MIND_ROW - 4] > 0.001 && row[4] <= frame.far;
        if !plain || scripted || !frame.keeps(&mind) {
            // Armed for a step it no longer takes: the script arms it again once it has settled.
            return None;
        }
        let mut velocity = told(&motion, &frame.keys.velocity).unwrap_or(NONE);
        if velocity.is_finite()
            && let Some(up) = told::<f64>(&motion, &frame.keys.vertical)
        {
            velocity.y = up as f32;
        }
        let yaw = YAW.to_radians();
        let turn = toward(row[16], frame.side * yaw, yaw * row[1].max(0.0) / SECONDS);
        Some(Work {
            at,
            twist: mind[7] - turn,
            turn,
            row: *row,
            mind,
            velocity,
            frame,
        })
    }

    fn frame_restore(&mut self, slot: i32) {
        if let Some(bones) = self.bones(slot) {
            let skeleton = bones.skeleton();
            let (turn, stride) = (bones.turn.clone(), bones.stride.clone());
            bones
                .legs
                .bind_mut()
                .restore_with(skeleton, Some(turn), Some(stride));
        }
    }

    /// All that follows the clip: overlay, sway, arms, then the feet, limits and floor plan.
    fn frame_pose(&mut self, work: &mut Work, out: &mut [f64; OUT]) {
        let (row, mind) = (work.row, work.mind);
        let slot = row[0] as i32;
        let flags = row[5] as i64;
        let on = |bit: i64| flags & bit != 0;
        out[0] = DRAWN;
        self.frame_sway(work);
        let frame = &work.frame;
        let now = [
            (on(SEEN), held::SEEN),
            (row[4] <= frame.far, held::NEAR),
            (row[4] <= frame.range, held::IN_RANGE),
            (true, held::AIMS),
            (on(EXPLICIT), held::EXPLICIT),
            (on(GIVEN), held::GIVEN),
            (work.twist.abs() >= 0.00001, held::TWISTED),
        ]
        .iter()
        .filter(|(when, _)| *when)
        .fold(0, |bits, (_, bit)| bits | bit);
        let mut arms = [0.0; FRAME];
        arms[1] = now as f64;
        arms[2] = row[6];
        arms[3] = work.twist;
        arms[4..7].copy_from_slice(&frame.up);
        arms[8] = row[2];
        arms[9..15].copy_from_slice(&row[7..13]);
        let ease = frame.ease.clone();
        let rig = self
            .figure(slot)
            .and_then(|figure| {
                if let (Some(blend), Some(held)) = (ease, figure.held.as_ref()) {
                    let pose = held.rig.bind().pose.clone();
                    if let Some(mut pose) = pose {
                        pose.bind_mut().pending = crate::figure_ease::step(blend, row[1]);
                    }
                }
                held::draw(figure, &arms)
            })
            .unwrap_or(held::UNDRAWN);
        let mut at = 2 + MIND_ROW;
        out[at..at + TOLD].copy_from_slice(&rig);
        at += TOLD;
        let seen = on(SEEN);
        let mut plan = frame.plan & if seen { !0 } else { !(1 | 32) };
        for (when, bit) in [(on(BEFORE), 8), (on(LANDING), 16), (seen, 64)] {
            plan |= if when { bit } else { 0 };
        }
        let limb = if frame.limb_turn > 0.0 && seen {
            frame.limb_turn.max(frame.leg_turn * row[2])
        } else {
            0.0
        };
        let arm = if seen { frame.arm_turn } else { -1.0 };
        let lower: [f64; TOLD_ROW] = [plan as f64, row[1], row[13], row[14], row[15], limb, arm];
        let limits = self.bones(slot).and_then(|bones| bones.limits);
        let feet = limits
            .and_then(|limits| self.plan_one(slot, &limits.row(&lower)))
            .unwrap_or([-1.0, row[15]]);
        let turned = self
            .bones(slot)
            .is_some_and(|bones| bones.turn.bind().turned());
        out[at] = work.twist;
        out[at + 1] = work.turn;
        out[at + 2] = feet[0];
        out[at + 3] = feet[1];
        out[at + 4] = f64::from(u8::from(turned));
        debug_assert_eq!(mind[0], frame.state);
    }

    /// The gun's idle hands over the clip, then the body's sway.
    fn frame_sway(&mut self, work: &mut Work) {
        let (row, mind) = (&work.row, &work.mind);
        let frame = &mut work.frame;
        let Some(figure) = self.figure(row[0] as i32) else {
            return;
        };
        let (Some(node), Some(bones), Some(hold)) = (
            Gd::<Node3D>::try_from_instance_id(figure.id).ok(),
            figure.bones.as_ref(),
            figure.held.as_ref(),
        ) else {
            return;
        };
        let Some(skeleton) = bones.skeleton() else {
            return;
        };
        if let Some((overlay, source)) = frame.overlay.as_mut() {
            let most = if frame.pop < 0.0 {
                -1.0
            } else {
                (frame.pop * row[1].max(0.0)).min(frame.pop_most)
            };
            let bones = Some(skeleton.clone());
            let (source, t, weight, gain) =
                frame.over.take().unwrap_or((*source, 0.0, 1.0, frame.gain));
            if source != 0 {
                overlay
                    .bind_mut()
                    .write(bones, source, t, weight, gain, most);
            }
        }
        let Some(sway) = frame.sway.as_mut() else {
            return;
        };
        let facing = if node.is_inside_tree() {
            node.get_global_transform().basis
        } else {
            node.get_transform().basis
        };
        let velocity = if work.velocity.is_finite() {
            work.velocity
        } else {
            let ahead = facing.col_c().try_normalized().unwrap_or(Vector3::ZERO);
            -ahead * row[2] as f32
        };
        let mut sway = sway.bind_mut();
        sway.step(
            row[1], velocity, facing, true, mind[2], row[6], true, mind[4], true,
        );
        if row[5] as i64 & SEEN == 0 || row[4] > frame.far {
            return;
        }
        let Some(space) = held::to_figure(hold.base, bones, &skeleton) else {
            return;
        };
        let x = ((row[4] - frame.near) / (frame.far - frame.near)).clamp(0.0, 1.0);
        let fade = 1.0 - x * x * (3.0 - 2.0 * x);
        sway.apply(
            Some(skeleton),
            frame.sway_bones.clone(),
            space,
            row[2],
            fade,
        );
    }
}
