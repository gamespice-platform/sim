//! `GSSimMedievalAnim`: one held weapon's animation clocks (swing, guard, draw, load, inspect, holster) and the hand's
//! pose from them. The script keeps the state and the events that start a movement.

use godot::builtin::{VarDictionary, vdict};
use godot::prelude::*;
use gs_sim_hold::pack_pose::{MedievalIn, smoothstep};
use gs_sim_math::Vec3;

pub(crate) mod controls;

use super::toward;
use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::pack_pose::GSSimPackPose;

names!(AnimNames {
    cue,
    struck,
    style,
    style_t,
    style_dur,
    blocking,
    block,
    draw,
    drawing,
    nocked,
    loaded,
    reloading,
    inspecting,
    holstered,
    inspect_s,
    holster_s,
    draw_s,
    load_s,
    heft,
    row = "_row",
    kernel = "_kernel",
    struck_sent = "_struck_sent",
    nock_wait = "_nock_wait",
    load_t = "_load_t",
    kick = "_kick",
    draw_full_sent = "_draw_full_sent",
    net_draw = "_net_draw",
    inspect_t = "_inspect_t",
    holster_to = "_holster_to",
    bolt_laid = "_bolt_laid",
    breath_t = "_breath_t",
    prev_draw = "_prev_draw",
    aim = "_aim",
    off = "_off",
    follow = "_follow",
});

thread_local! {
    static KEYS: AnimNames = AnimNames::default();
}

/// How far through a swing it lands (`ZzWeaponPose.STRIKE_AT`).
const STRIKE_AT: f64 = 0.45;

/// What works the weapon's string.
#[derive(Clone, Copy, PartialEq)]
enum Pull {
    None,
    /// Drawn by the hand, an arrow nocked on it.
    Bow,
    /// Cocked, a bolt laid before it.
    Crossbow,
}

fn pull_of(row: &VarDictionary) -> Pull {
    if row
        .get("projectile")
        .is_some_and(|p| p.to_string() == "arrow")
    {
        Pull::Bow
    } else if row.contains_key("string") {
        Pull::Crossbow
    } else {
        Pull::None
    }
}

fn row_of(anim: &Gd<Object>, k: &AnimNames) -> VarDictionary {
    any_dict::element(&anim.get(&k.row))
}

/// The hand's pose and what the held weapon shows with it.
#[derive(Clone, Copy, Default)]
pub(super) struct Pose {
    pub(super) pos: Vector3,
    /// Degrees.
    pub(super) rot: Vector3,
    pub(super) string_pull: f64,
    pub(super) nock: bool,
    pub(super) off_string: f64,
    block: f64,
    inspect: f64,
    pub(super) holstered: f64,
}

impl Pose {
    /// The dictionary an animation that overrides `pose` answers with.
    pub(super) fn from_answer(answer: &VarDictionary) -> Self {
        let number = |key| super::number(answer, key, 0.0);
        Self {
            pos: super::vector(answer, "pos").unwrap_or_default(),
            rot: super::vector(answer, "rot").unwrap_or_default(),
            string_pull: number("string_pull"),
            nock: answer.get("nock").is_some_and(|v| v.booleanize()),
            off_string: number("off_string"),
            block: number("block"),
            inspect: number("inspect"),
            holstered: number("holstered"),
        }
    }
}

fn gd(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// The pose now. Without its key tables (the weapon was never configured) the hand is at rest.
pub(super) fn pose_of(anim: &Gd<Object>) -> Pose {
    KEYS.with(|k| {
        let number = |name| read::<f64>(anim, name);
        let yes = |name| read::<bool>(anim, name);
        let pull = pull_of(&row_of(anim, k));
        let reloading = yes(&k.reloading) && pull == Pull::Crossbow;
        let load = if reloading {
            (number(&k.load_t) / number(&k.load_s).max(0.01)).clamp(0.0, 1.0)
        } else {
            -1.0
        };
        let off_string = match pull {
            Pull::Bow => number(&k.off),
            _ if reloading => (load.min(1.0 - load) * 8.0).clamp(0.0, 1.0),
            _ => 0.0,
        };
        let inspecting = yes(&k.inspecting);
        let inspect = if inspecting {
            (number(&k.inspect_t) / number(&k.inspect_s).max(0.01)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let style = read::<i64>(anim, &k.style);
        let draw = number(&k.draw);
        let block = number(&k.block);
        let holstered = number(&k.holstered);
        let (pos, rot) =
            held::<GSSimPackPose>(anim, &k.kernel).map_or_else(Default::default, |kernel| {
                let (pos, rot) = kernel.bind().medieval.pose(&MedievalIn {
                    style: usize::try_from(style).unwrap_or(0),
                    swing: number(&k.style_t) / number(&k.style_dur).max(0.001),
                    heft: number(&k.heft),
                    aim: if pull == Pull::Bow {
                        number(&k.aim)
                    } else {
                        0.0
                    },
                    load,
                    block,
                    inspect: if inspecting { inspect } else { -1.0 },
                    holstered,
                    busy: style != 0 || inspecting || draw > 0.05,
                    breath: number(&k.breath_t),
                    kick: number(&k.kick),
                });
                (gd(pos), gd(rot))
            });
        Pose {
            pos,
            rot,
            string_pull: draw,
            nock: yes(if pull == Pull::Bow {
                &k.nocked
            } else {
                &k.loaded
            }),
            off_string,
            block,
            inspect,
            holstered,
        }
    })
}

/// Steps every clock by `dt`. The signals go out last, so what a listener starts is not written over.
pub(super) fn step(anim: &mut Gd<Object>, dt: f64) {
    KEYS.with(|k| {
        let mut cues: Vec<&'static str> = Vec::new();
        let mut struck = None;
        let number = |anim: &Gd<Object>, name| read::<f64>(anim, name);

        let breath = number(anim, &k.breath_t) + dt;
        write(anim, &k.breath_t, breath);
        let guard = if read::<bool>(anim, &k.blocking) {
            1.0
        } else {
            0.0
        };
        let block = toward(number(anim, &k.block), guard, dt * 7.0);
        write(anim, &k.block, block);

        let style = read::<i64>(anim, &k.style);
        if style != 0 {
            let mut at = number(anim, &k.style_t) + dt;
            let through = at / number(anim, &k.style_dur).max(0.001);
            if through >= STRIKE_AT && !read::<bool>(anim, &k.struck_sent) {
                write(anim, &k.struck_sent, true);
                struck = Some(style);
            }
            if through >= 1.0 {
                write(anim, &k.style, 0_i64);
                at = 0.0;
            }
            write(anim, &k.style_t, at);
        }

        let kick = toward(number(anim, &k.kick), 0.0, dt * 4.0);
        write(anim, &k.kick, kick);
        let away = toward(
            number(anim, &k.holstered),
            number(anim, &k.holster_to),
            dt / number(anim, &k.holster_s).max(0.01),
        );
        write(anim, &k.holstered, away);
        if read::<bool>(anim, &k.inspecting) {
            let mut looked = number(anim, &k.inspect_t) + dt;
            if looked >= number(anim, &k.inspect_s) {
                write(anim, &k.inspecting, false);
                looked = 0.0;
            }
            write(anim, &k.inspect_t, looked);
        }

        match pull_of(&row_of(anim, k)) {
            Pull::Bow => step_bow(anim, k, dt, &mut cues),
            Pull::Crossbow => step_crossbow(anim, k, dt, &mut cues),
            Pull::None => {}
        }

        if let Some(style) = struck {
            anim.emit_signal(&k.struck, &[style.to_variant()]);
        }
        for name in cues {
            anim.emit_signal(&k.cue, &[StringName::from(name).to_variant()]);
        }
    });
}

fn step_bow(anim: &mut Gd<Object>, k: &AnimNames, dt: f64, cues: &mut Vec<&'static str>) {
    let number = |anim: &Gd<Object>, name| read::<f64>(anim, name);
    let mut draw = number(anim, &k.draw);
    if draw > 0.0 {
        write(anim, &k.prev_draw, draw);
    }
    let watched = number(anim, &k.net_draw);
    if watched >= 0.0 {
        draw = toward(draw, watched, dt * 6.0);
    } else if read::<bool>(anim, &k.drawing) {
        draw = (draw + dt / number(anim, &k.draw_s).max(0.01)).min(1.0);
        if draw >= 1.0 && !read::<bool>(anim, &k.draw_full_sent) {
            write(anim, &k.draw_full_sent, true);
            cues.push("draw_full");
        }
    } else {
        draw = toward(draw, 0.0, dt * 4.0);
    }
    write(anim, &k.draw, draw);

    // The bow stays up for a moment after the shot, then comes down.
    let follow = (number(anim, &k.follow) - dt).max(0.0);
    write(anim, &k.follow, follow);
    let raised = smoothstep(0.0, 0.25, draw);
    let aim = number(anim, &k.aim);
    if raised >= aim {
        write(anim, &k.aim, raised);
    } else if follow <= 0.0 {
        write(anim, &k.aim, toward(aim, raised, dt * 2.2));
    }

    let nocked = read::<bool>(anim, &k.nocked);
    let fingers = if nocked {
        smoothstep(0.0, 0.12, draw)
    } else {
        0.0
    };
    let off = number(anim, &k.off);
    let off = if fingers >= off {
        fingers
    } else {
        toward(off, fingers, dt * 3.0)
    };
    write(anim, &k.off, off);
    if !nocked {
        let wait = number(anim, &k.nock_wait) - dt;
        write(anim, &k.nock_wait, wait);
        if wait <= 0.0 {
            write(anim, &k.nocked, true);
            cues.push("nock");
        }
    }
}

fn step_crossbow(anim: &mut Gd<Object>, k: &AnimNames, dt: f64, cues: &mut Vec<&'static str>) {
    let number = |anim: &Gd<Object>, name| read::<f64>(anim, name);
    if read::<bool>(anim, &k.reloading) {
        let at = number(anim, &k.load_t) + dt;
        let whole = number(anim, &k.load_s);
        write(anim, &k.load_t, at);
        if at >= whole * 0.82 && !read::<bool>(anim, &k.bolt_laid) {
            write(anim, &k.bolt_laid, true);
            cues.push("bolt_laid");
        }
        if at >= whole {
            write(anim, &k.reloading, false);
            write(anim, &k.loaded, true);
            write(anim, &k.draw, 1.0);
            cues.push("reload_done");
        } else {
            write(
                anim,
                &k.draw,
                (at / (whole * 0.8).max(0.01)).clamp(0.0, 1.0),
            );
        }
    } else if read::<bool>(anim, &k.loaded) {
        let draw = toward(number(anim, &k.draw), 1.0, dt * 3.0);
        write(anim, &k.draw, draw);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMedievalAnim {}

#[godot_api]
impl GSSimMedievalAnim {
    #[func]
    fn block(mut anim: Gd<Object>, on: bool) {
        let _entered = crate::stock::entered(&anim, "set_blocking");
        controls::block(&mut anim, on);
    }
    #[func]
    fn draw(mut anim: Gd<Object>, fraction: f64) {
        let _entered = crate::stock::entered(&anim, "set_draw");
        controls::draw(&mut anim, fraction);
    }
    #[func]
    fn reload(mut anim: Gd<Object>, on: bool, duration: f64) {
        let _entered = crate::stock::entered(&anim, "set_reloading");
        controls::reload(&mut anim, on, duration);
    }
    #[func]
    fn loose(mut anim: Gd<Object>) {
        let _entered = crate::stock::entered(&anim, "loose");
        controls::loose(&mut anim);
    }
    #[func]
    fn swing(mut anim: Gd<Object>, style: i64, duration: f64) -> i64 {
        let _entered = crate::stock::entered(&anim, "start_use");
        controls::swing(&mut anim, style, duration)
    }
    #[func]
    fn use_count(&self, style: i64, sender: Gd<Object>) {
        controls::count(sender, style);
    }
    #[func]
    fn loose_count(&self, _charge: f64, style: i64, sender: Gd<Object>) {
        controls::count(sender, style);
    }

    /// Steps a `ZzWeaponAnim` by `dt` seconds and emits its `struck` and `cue` signals.
    #[func]
    fn advance(mut anim: Gd<Object>, dt: f64) {
        crate::calls::hit("GSSimMedievalAnim.advance");
        step(&mut anim, dt);
    }

    /// The hand's pose now: `{pos, rot, string_pull, nock, off_string, block, inspect, holstered}`.
    #[func]
    fn pose(anim: Gd<Object>) -> VarDictionary {
        crate::calls::hit("GSSimMedievalAnim.pose");
        let p = pose_of(&anim);
        vdict! {
            "pos" => p.pos,
            "rot" => p.rot,
            "string_pull" => p.string_pull,
            "nock" => p.nock,
            "off_string" => p.off_string,
            "block" => p.block,
            "inspect" => p.inspect,
            "holstered" => p.holstered,
        }
    }
}
