//! `GSSimLookAtMeLook`: what one player of Look At Me sees each frame and rides each tick: which level is drawn, what
//! they would use, the step they are on, and the lift car under them.

use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::Node3D;
use godot::prelude::*;

use super::play::{
    CARRIES, GAME, Here, Keys, LEVEL, LOOKS, Obj, PLAYER, carry, object, pose_level, table, text,
    vector,
};
use crate::any_dict::element;
use crate::names::{alive, names, read, write};

/// [`GAME`]'s `_done` and `_given`: a game with its own say about when a step is done.
const JUDGES: u32 = 0b110;
/// Metres past the game's reach that something may still be used from.
const SLACK: f64 = 0.6;
/// Nearer than this, looking away does not matter.
const CLOSE: f64 = 0.8;
const FACING: f64 = 0.55;
/// `LmPlayer.EYE_HEIGHT`, and how much of it is left crouched.
const EYE_HEIGHT: f64 = 1.6;
const EYE_CROUCHED: f64 = 0.6;

names!(Own {
    done = "_done",
    eye_position,
    items,
    lift_carry,
    look_direction,
    pitch,
    yaw,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeLook {
    k: Keys,
    own: Own,
}

/// The nearest thing in reach so far.
struct Nearest {
    eye: Vector3,
    look: Vector3,
    reach: f64,
    best: f64,
    found: VarDictionary,
}

impl Nearest {
    /// Whether `at` is nearer than anything before it, in reach and in front of the eye.
    fn takes(&mut self, at: Vector3) -> bool {
        let to = at - self.eye;
        let d = f64::from(to.length());
        if d > self.reach || (d > CLOSE && f64::from(self.look.dot(to)) / d < FACING) {
            return false;
        }
        let nearer = d < self.best;
        if nearer {
            self.best = d;
        }
        nearer
    }

    fn put(&mut self, kind: &str, id: &Variant, line: &str) {
        self.found = vdict! { "kind" => kind, "id" => id, "text" => line };
    }
}

/// Where `player`'s eye is in the simulation and which way it looks; none without a controller.
fn eye_of(player: &mut Obj, k: &Keys, own: &Own) -> Option<(Vector3, Vector3)> {
    if PLAYER.own(player) & LOOKS != 0 {
        let eye = player.call(&own.eye_position, &[]).try_to().ok()?;
        let look = player.call(&own.look_direction, &[]).try_to().ok()?;
        return Some((eye, look));
    }
    let state =
        alive::<Object>(player, &k.controller).and_then(|c| alive::<Object>(&c, &k.state))?;
    let crouching = crate::fps_state::read::<f64>(&state, "crouch_fraction") > 0.5;
    let up = EYE_HEIGHT * if crouching { EYE_CROUCHED } else { 1.0 };
    let turn = |name: &StringName| read::<f64>(&state, name).to_radians() as f32;
    let view = Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(turn(&own.pitch), turn(&own.yaw), 0.0),
    );
    let at: Vector3 = crate::fps_state::read(&state, "position");
    Some((at + Vector3::new(0.0, up as f32, 0.0), -view.col_c()))
}

fn doc_of(row: &VarDictionary) -> VarDictionary {
    row.get("doc").map(|v| element(&v)).unwrap_or_default()
}

#[godot_api]
impl GSSimLookAtMeLook {
    /// Draws level `number` of `levels` and no other.
    #[func]
    pub(super) fn show_only(&self, levels: AnyDictionary, number: i64) {
        crate::calls::hit("GSSimLookAtMeLook.show_only");
        for (n, level) in levels.iter_shared() {
            if let Some(mut level) = object(&level).and_then(|l| l.try_cast::<Node3D>().ok()) {
                level.set_visible(n.try_to::<i64>().is_ok_and(|n| n == number));
            }
        }
    }

    /// The line of the first step in the level's document that `player` has not done.
    #[func(gd_self)]
    pub(super) fn step(this: Gd<Self>, mut game: Obj, player: Obj, level: Obj) -> GString {
        crate::calls::hit("GSSimLookAtMeLook.step");
        let me = this.bind();
        let asked = GAME.own(&game) & JUDGES != 0;
        let here = Here {
            player: &player,
            level: &level,
            local: Vector3::ZERO,
            opened: table(&player, &me.k.opened),
            doors: table(&level, &me.k.doors),
            k: &me.k,
        };
        let steps = table(&level, &me.k.doc)
            .get("steps")
            .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok());
        for step in steps.iter().flat_map(|steps| steps.iter_shared()) {
            let step = element(&step);
            let when = step.get("when").map(|v| element(&v)).unwrap_or_default();
            let done = if asked {
                game.call(
                    &me.own.done,
                    &[
                        player.to_variant(),
                        level.to_variant(),
                        when.to_variant(),
                        "".to_variant(),
                    ],
                )
                .booleanize()
            } else {
                here.done(&when, "")
            };
            if !done {
                return GString::from(text(&step, "text").unwrap_or_default().as_str());
            }
        }
        GString::from("Get out")
    }

    /// What `player` would use now: `{"kind": item|door|station, "id", "text"}`, or empty.
    #[func(gd_self)]
    pub(super) fn target(
        this: Gd<Self>,
        mut player: Obj,
        level: Gd<Node3D>,
        reach: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimLookAtMeLook.target");
        let me = this.bind();
        let k = &me.k;
        if read::<f64>(&player, &k.caught_left) > 0.0 {
            return VarDictionary::new();
        }
        let Some((eye, look)) = eye_of(&mut player, k, &me.own) else {
            return VarDictionary::new();
        };
        let mut near = Nearest {
            eye: eye - level.get_position(),
            look,
            reach: reach + SLACK,
            best: reach + SLACK,
            found: VarDictionary::new(),
        };
        let level = level.upcast::<Object>();
        let taken = table(&player, &k.taken);
        for (id, row) in table(&level, &me.own.items).iter_shared() {
            let row = element(&row);
            if taken.contains_key(&id) || !near.takes(vector(&row, "at") + Vector3::UP * 0.9) {
                continue;
            }
            let name = text(&doc_of(&row), "name").unwrap_or_default();
            near.put("item", &id, &format!("Take the {}", name.to_lowercase()));
        }
        let used = table(&player, &k.used);
        for (id, row) in table(&level, &k.stations).iter_shared() {
            let row = element(&row);
            if used.contains_key(&id) || !near.takes(vector(&row, "at") + Vector3::UP * 0.8) {
                continue;
            }
            let verb = text(&doc_of(&row), "verb").unwrap_or_else(|| "Use it".into());
            near.put("station", &id, &verb);
        }
        let opened = table(&player, &k.opened);
        for (id, row) in table(&level, &k.doors).iter_shared() {
            let row = element(&row);
            if opened.contains_key(&id) || !near.takes(vector(&row, "centre") + Vector3::UP * 1.2) {
                continue;
            }
            let label = text(&doc_of(&row), "label").unwrap_or_else(|| "door".into());
            near.put("door", &id, &format!("Open the {}", label.to_lowercase()));
        }
        near.found
    }

    /// Before `player`'s move of `tick`: poses the cars of `level` for it and takes them along with the one they stand
    /// on. The motor does not carry riders.
    #[func(gd_self)]
    pub(super) fn lift(this: Gd<Self>, player: Obj, level: Gd<Node3D>, tick: i64, tick_rate: i64) {
        crate::calls::hit("GSSimLookAtMeLook.lift");
        let me = this.bind();
        let rate = tick_rate.max(1) as f64;
        let (from, now) = ((tick - 1) as f64 / rate, tick as f64 / rate);
        let mut script = level.clone().upcast::<Object>();
        pose_level(&mut script, now, &me.k);
        if LEVEL.own(&script) & CARRIES == 0 {
            carry(&player, &level, from, now, &me.k);
            return;
        }
        let Some(mut state) = alive::<Object>(&player, &me.k.controller)
            .and_then(|c| alive::<Object>(&c, &me.k.state))
        else {
            return;
        };
        let mut at: Vector3 = read(&state, &me.k.position);
        let dy = script
            .call(
                &me.own.lift_carry,
                &[
                    (at - level.get_position()).to_variant(),
                    from.to_variant(),
                    now.to_variant(),
                ],
            )
            .try_to_relaxed::<f64>()
            .unwrap_or(0.0);
        if dy != 0.0 {
            at.y = (f64::from(at.y) + dy) as f32;
            write(&mut state, &me.k.position, at);
        }
    }
}
