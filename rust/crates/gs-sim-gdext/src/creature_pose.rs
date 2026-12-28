//! One creature of zz-historical-monsters or npc-bugged-up, drawn and walked.
//!
//! `GSSimCreaturePose` and `GSSimBugPose` hold a drawn body's clocks, work its procedural pose out
//! (the kernel is `gs_sim_creature`) and set it. `GSSimCreatureDriver` plays them every frame, as a
//! child of the view, and `GSSimCreatureGait` measures the walk every physics frame, as a child of
//! the body. The scripts only say what plays.

use std::rc::Rc;

use godot::classes::{INode, Node, Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_creature::beast::{Act, BONES, Kind, Pose, Rest, pose};
use gs_sim_creature::bug;
use gs_sim_math::Vec3;

use crate::figure::xf;
use crate::names::{names, read, write};
use crate::stock::Stock;

fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCreaturePose {
    skeleton: Option<Gd<Skeleton3D>>,
    kind: Option<Kind>,
    rests: Vec<Rest>,
    last: Pose,
    pivot: Option<Gd<Node3D>>,
    stride: f64,
    height: f64,
    length: f64,
    #[init(val = -1)]
    anim: i64,
    t: f64,
    phase: f64,
}

#[godot_api]
impl GSSimCreaturePose {
    #[constant]
    const API: i64 = 1;

    /// A body as measured, one entry per bone of [param skeleton]: its name, its local rest, its
    /// rest in the model's axes and that basis inverted. [param archetype] is 0 for the T-Rex's
    /// pose, 1 for the cat's, 2 for the bear's. False (and nothing is posed) for anything else.
    #[func]
    fn bind(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        archetype: i64,
        names: PackedStringArray,
        locals: Array<Transform3D>,
        globals: Array<Basis>,
        inverses: Array<Basis>,
    ) -> bool {
        crate::calls::hit("GSSimCreaturePose.bind");
        self.kind = Kind::from_index(archetype);
        let bones = names.len();
        if locals.len() != bones || globals.len() != bones || inverses.len() != bones {
            self.kind = None;
        }
        let rows = |basis: Basis| xf(&Transform3D::new(basis, Vector3::ZERO)).rows;
        self.rests = names
            .as_slice()
            .iter()
            .zip(locals.iter_shared())
            .zip(globals.iter_shared().zip(inverses.iter_shared()))
            .map(|((name, local), (global, inverse))| {
                let name = name.to_string();
                Rest {
                    slot: BONES.iter().position(|bone| *bone == name),
                    local: xf(&local).rows,
                    global: rows(global),
                    inverse: rows(inverse),
                }
            })
            .collect();
        self.skeleton = skeleton;
        self.kind.is_some() && self.skeleton.is_some()
    }

    /// Works the pose out and turns every bone. False when there is no body to turn.
    #[func]
    fn apply(&mut self, anim: i64, t: f64, phase: f64, speed: f64, variant: i64) -> bool {
        crate::calls::hit("GSSimCreaturePose.apply");
        let (Some(kind), Some(skeleton)) = (self.kind, self.skeleton.as_mut()) else {
            return false;
        };
        if !skeleton.is_instance_valid() {
            return false;
        }
        self.last = pose(
            kind,
            &Act {
                anim,
                t,
                phase,
                speed,
                variant,
            },
        );
        for (bone, rest) in (0_i32..).zip(&self.rests) {
            let [x, y, z, w] = rest.rotation(&self.last);
            skeleton.set_bone_pose_rotation(bone, Quaternion::new(x, y, z, w));
        }
        true
    }

    /// What the whole body turns on, how many turns of the walk a metre takes, and the size of the
    /// model that a pose's lift and lunge are fractions of.
    #[func]
    fn stand(&mut self, pivot: Option<Gd<Node3D>>, stride: f64, height: f64, length: f64) {
        crate::calls::hit("GSSimCreaturePose.stand");
        self.pivot = pivot;
        self.stride = stride;
        self.height = height;
        self.length = length;
    }

    /// Runs the clocks on by [param delta] and draws the pose. A new [param anim] starts at 0.
    #[func]
    pub(crate) fn step(&mut self, anim: i64, speed: f64, variant: i64, delta: f64) -> bool {
        crate::calls::hit("GSSimCreaturePose.step");
        if anim != self.anim {
            self.anim = anim;
            self.t = 0.0;
        }
        self.t += delta;
        self.phase += speed * delta * self.stride;
        if !self.apply(anim, self.t, self.phase, speed, variant) {
            return false;
        }
        if let Some(pivot) = self.pivot.as_mut().filter(|p| p.is_instance_valid()) {
            let turn = self.last.root;
            pivot.set_rotation_degrees(vector(turn));
            pivot.set_position(Vector3::new(
                0.0,
                (self.last.lift * self.height) as f32,
                (-self.last.lunge * self.length) as f32,
            ));
        }
        true
    }

    /// The whole body's tip of the last pose, degrees.
    #[func]
    fn root(&self) -> Vector3 {
        crate::calls::hit("GSSimCreaturePose.root");
        vector(self.last.root)
    }

    /// How far the last pose lifts the body, as a fraction of its height.
    #[func]
    fn lift(&self) -> f64 {
        crate::calls::hit("GSSimCreaturePose.lift");
        self.last.lift
    }

    /// How far the last pose throws the body forward, as a fraction of its length.
    #[func]
    fn lunge(&self) -> f64 {
        crate::calls::hit("GSSimCreaturePose.lunge");
        self.last.lunge
    }
}

struct Pivot {
    node: Gd<Node3D>,
    slot: usize,
    rest: gs_sim_math::Xform,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBugPose {
    pivots: Vec<Pivot>,
    fall: f64,
    #[init(val = -1)]
    anim: i64,
    t: f64,
    phase: f64,
    clock: f64,
}

/// The bug's walk and its run.
const STEPPING: std::ops::RangeInclusive<i64> = 1..=2;

#[godot_api]
impl GSSimBugPose {
    #[constant]
    const API: i64 = 1;

    /// Another pivot, at its rest now: per side (left first) three legs, three shins, the feeler,
    /// the mandible and the wing, then the abdomen, the stinger, the head and the body.
    #[func]
    fn add_pivot(&mut self, slot: i64, node: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimBugPose.add_pivot");
        let (Some(node), Ok(slot)) = (node, usize::try_from(slot)) else {
            return;
        };
        if slot < bug::PIVOTS {
            let rest = xf(&node.get_transform());
            self.pivots.push(Pivot { node, slot, rest });
        }
    }

    /// Works the pose out and moves every pivot; returns how far over a dead bug has gone, 0 to 1.
    #[func]
    fn apply(&mut self, anim: i64, t: f64, phase: f64, clock: f64) -> f64 {
        crate::calls::hit("GSSimBugPose.apply");
        let act = bug::Act {
            anim,
            t,
            phase,
            clock,
        };
        let pose = bug::pose(&act, &mut self.fall);
        for pivot in &mut self.pivots {
            if !pivot.node.is_instance_valid() {
                continue;
            }
            let rows = bug::turned(&pivot.rest.rows, pose.turns[pivot.slot]);
            let mut origin = pivot.rest.origin;
            if pivot.slot == bug::BODY {
                origin = origin + pose.body;
            }
            let basis = Basis::from_rows(vector(rows[0]), vector(rows[1]), vector(rows[2]));
            pivot
                .node
                .set_transform(Transform3D::new(basis, vector(origin)));
        }
        self.fall
    }

    /// Runs the clocks on by [param delta] and draws the pose. A new [param anim] starts at 0.
    #[func]
    pub(crate) fn step(&mut self, anim: i64, speed: f64, delta: f64) -> f64 {
        crate::calls::hit("GSSimBugPose.step");
        if anim != self.anim {
            self.anim = anim;
            self.t = 0.0;
        }
        self.t += delta;
        self.clock += delta;
        if STEPPING.contains(&anim) {
            self.phase += delta * (4.0 + speed * 1.6);
        }
        self.apply(anim, self.t, self.phase, self.clock)
    }
}

names!(Keys {
    action,
    anim,
    effective_anim,
    manual,
    speed,
    variant,
});

/// What a driver plays.
enum Drawn {
    Creature(Gd<GSSimCreaturePose>),
    Bug(Gd<GSSimBugPose>),
}

/// Plays its parent view's pose every frame: the view's `anim`, `speed` and `variant`, unless the
/// view is `manual`.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimCreatureDriver {
    keys: Keys,
    view: Option<Gd<Node>>,
    drawn: Option<Drawn>,
    _base: Base<Node>,
}

#[godot_api]
impl GSSimCreatureDriver {
    /// The view to read and the `GSSimCreaturePose` or `GSSimBugPose` it is drawn with.
    #[func]
    fn drive(&mut self, view: Option<Gd<Node>>, pose: Option<Gd<RefCounted>>) {
        crate::calls::hit("GSSimCreatureDriver.drive");
        self.view = view;
        self.drawn = pose.and_then(|pose| match pose.try_cast::<GSSimCreaturePose>() {
            Ok(creature) => Some(Drawn::Creature(creature)),
            Err(other) => other.try_cast::<GSSimBugPose>().ok().map(Drawn::Bug),
        });
    }
}

#[godot_api]
impl INode for GSSimCreatureDriver {
    fn process(&mut self, delta: f64) {
        let k = &self.keys;
        let Some(view) = self.view.as_ref().filter(|v| v.is_instance_valid()) else {
            return;
        };
        if read::<bool>(view, &k.manual) {
            return;
        }
        let anim = read::<i64>(view, &k.anim);
        let speed = read::<f64>(view, &k.speed);
        match &mut self.drawn {
            Some(Drawn::Creature(pose)) => {
                let variant = read::<i64>(view, &k.variant);
                pose.bind_mut().step(anim, speed, variant, delta);
            }
            Some(Drawn::Bug(pose)) => {
                pose.bind_mut().step(anim, speed, delta);
            }
            None => {}
        }
    }
}

const IDLE: i64 = 0;
const WALK: i64 = 1;
const RUN: i64 = 2;

/// Slower than this stands still, metres a second.
const STANDING: f64 = 0.4;

static MONSTER: Stock = Stock::new("zhm_body.gd", &["effective_anim"]);
static BUG: Stock = Stock::new("bug_body.gd", &["effective_anim"]);

/// Measures how fast its body really moves and tells the view what to play: the body's `action`
/// while it has one, else standing, walking or running.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimCreatureGait {
    keys: Rc<Keys>,
    body: Option<Gd<Node3D>>,
    view: Option<Gd<Node>>,
    run_speed: f64,
    with_variant: bool,
    speed: f64,
    last: Vector3,
    _base: Base<Node>,
}

#[godot_api]
impl GSSimCreatureGait {
    /// [param view] may be null (nothing drawn). Faster than [param run_speed] runs.
    #[func]
    fn bind(
        &mut self,
        body: Option<Gd<Node3D>>,
        view: Option<Gd<Node>>,
        run_speed: f64,
        with_variant: bool,
    ) {
        crate::calls::hit("GSSimCreatureGait.bind");
        self.body = body;
        self.view = view;
        self.run_speed = run_speed;
        self.with_variant = with_variant;
        self.reset();
    }

    /// The body was placed, not walked: measure from here on.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimCreatureGait.reset");
        if let Some(body) = self.body.as_ref().filter(|b| b.is_instance_valid()) {
            self.last = if body.is_inside_tree() {
                body.get_global_position()
            } else {
                body.get_position()
            };
        }
    }

    /// The smoothed flat speed, metres a second.
    #[func]
    fn speed(&self) -> f64 {
        crate::calls::hit("GSSimCreatureGait.speed");
        self.speed
    }

    /// What plays at this speed with this `action` (-1 for none).
    #[func]
    fn playing(&self, action: i64) -> i64 {
        crate::calls::hit("GSSimCreatureGait.playing");
        self.gait(action)
    }
}

impl GSSimCreatureGait {
    fn gait(&self, action: i64) -> i64 {
        if action >= 0 {
            action
        } else if self.speed < STANDING {
            IDLE
        } else if self.speed > self.run_speed {
            RUN
        } else {
            WALK
        }
    }
}

#[godot_api]
impl INode for GSSimCreatureGait {
    fn physics_process(&mut self, delta: f64) {
        let Some(body) = self.body.clone().filter(|b| b.is_instance_valid()) else {
            return;
        };
        if delta <= 0.0 || !body.is_inside_tree() {
            return;
        }
        let at = body.get_global_position();
        let moved = Vector3::new(at.x - self.last.x, 0.0, at.z - self.last.z);
        let now = f64::from(moved.length()) / delta;
        self.speed += (now - self.speed) * (delta * 8.0).clamp(0.0, 1.0);
        self.last = at;
        let Some(mut view) = self.view.clone().filter(|v| v.is_instance_valid()) else {
            return;
        };
        let k = Rc::clone(&self.keys);
        write(&mut view, &k.speed, self.speed);
        if self.with_variant {
            write(&mut view, &k.variant, read::<i64>(&body, &k.variant));
        }
        // An override may ask for `speed()`, so nothing of this node is borrowed by the call.
        let own = if self.with_variant {
            MONSTER.own(&body)
        } else {
            BUG.own(&body)
        };
        let anim = if own & 1 != 0 {
            let _free = self.base_mut();
            body.clone()
                .call(&k.effective_anim, &[])
                .try_to_relaxed()
                .unwrap_or(IDLE)
        } else {
            self.gait(read(&body, &k.action))
        };
        write(&mut view, &k.anim, anim);
    }
}
