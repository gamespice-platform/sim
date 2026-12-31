//! `GSSimBotMind` acting one whole think (`GSBotBrain._act`, `GSBotTricks.apply` and
//! `GSBotUnstick.step`) on state that stays here between thinks. It stops where the script must
//! answer a query, and says where; what it asks itself are the world's callables, on the main thread.

use crate::brain::{GSSimBotMind, v3};
use crate::brain_goal::walkable_near;
use crate::brain_style::code as styled;
use godot::prelude::*;
use gs_sim_brain::aim::View;
use gs_sim_brain::fight::{FirstShot, set_move};
use gs_sim_brain::memory::{Seen, event};
use gs_sim_brain::num::{Stream, Vec2, Vec3, scale3};
use gs_sim_brain::recall::{Kind, choose, did};
use gs_sim_brain::tricks::{Input, packed};
use gs_sim_brain::unstick::{self, Legs};
use gs_sim_brain::{FightIn, Strafe};

/// How many values [`GSSimBotMind::body_load`], [`GSSimBotMind::set_think`],
/// [`GSSimBotMind::think_act`]'s `io` and its answer hold.
const BODY_LEN: usize = 11;
const RULES_LEN: usize = 9;
const IO_LEN: usize = 9;
pub(crate) const ROW_LEN: usize = 28;

/// [`GSSimBotMind::think_act`]'s flags. The first three are `act_calm`'s.
pub(crate) mod flag {
    pub const STYLE: i64 = 1;
    /// Nothing holds it to a place (`act_calm`'s, read there from the same bits).
    pub const FREE: i64 = 2;
    pub const TETHERED: i64 = 4;
    pub const SEEN: i64 = 8;
    pub const GOING: i64 = 16;
    pub const PRESS: i64 = 32;
    pub const GROUNDED: i64 = 64;
    pub const WALL_RUNNING: i64 = 128;
    pub const AIR_JUMP_READY: i64 = 256;
    pub const RIDING: i64 = 512;
    /// Walks ask `set_ways`' world for routes and rides.
    pub const WAYS: i64 = 1024;
    pub const FETCH: i64 = 2048;
    /// It picks its own next waypoint (batched thinks only).
    pub const PICK: i64 = 4096;
    /// It probes for walls and frees itself when stuck (batched thinks only).
    pub const FREES: i64 = 8192;
    /// Its tricks and its unstick wait for what a learned policy says of the act.
    pub const ACT_ONLY: i64 = 16384;
}

/// What is left for the script ([`GSSimBotMind::think_act`]'s first value).
pub(crate) mod stage {
    pub const DONE: f64 = 0.0;
    pub const ROAM: f64 = 1.0;
    pub const STYLE_WALK: f64 = 2.0;
    pub const LISTEN_WALK: f64 = 3.0;
    pub const GOING: f64 = 4.0;
    pub const COVER_WALK: f64 = 5.0;
    pub const VANTAGE: f64 = 6.0;
    pub const HIDE: f64 = 7.0;
    pub const HIDE_RELOAD: f64 = 8.0;
    pub const WALL: f64 = 9.0;
}

/// The intent's buttons, `GSBotIntentTable`'s bits.
mod press {
    pub const FIRE: i64 = 1;
    pub const CROUCH: i64 = 2;
    pub const JUMP: i64 = 4;
    pub const WALK: i64 = 8;
    pub const THROW: i64 = 32;
    pub const USE: i64 = 64;
}

/// The states the answer names, by number; the goal's own kind goes by 0, as roaming does.
mod state {
    pub const FIGHT: i64 = 1;
    pub const RETREAT: i64 = 2;
    /// `style_lead`'s 1 to 6 follow from here: cover is 3, rush 8.
    pub const STYLES: i64 = 2;
    pub const COVER: i64 = 3;
    pub const RUSH: i64 = 8;
    pub const SEARCH: i64 = 9;
    pub const LISTEN: i64 = 10;
    pub const PICKUP: i64 = 11;
}

/// The tricks' scenes, `GSBotTricks._SCENES`' codes.
mod scene {
    pub const CLOSE: i64 = 1;
    pub const CHASE: i64 = 2;
    pub const FLEE: i64 = 3;
    pub const ROAM: i64 = 4;
    pub const COVER: i64 = 5;
}

/// What happened, for the script's mirrors; the `recall::did` bits sit from [`DID`](happened::DID).
pub(crate) mod happened {
    pub const FIRST_SHOT: i64 = 1;
    /// Somebody seen, lost or heard: no picking up now.
    pub const BUSY: i64 = 2;
    pub const DID: i64 = 2;
    /// The floor was looked over: the script need not.
    pub const LOOKED: i64 = 256;
}

/// `calm_row`'s first values the script or this step reads.
mod calm {
    pub const WALKED: f64 = 1.0;
    pub const VANTAGE: f64 = 2.0;
    pub const WALK: f64 = 3.0;
    pub const RECALLED: f64 = 5.0;
    pub const ROAMED: f64 = 6.0;
    pub const FETCHED: f64 = 7.0;
}

/// What the mind keeps of its body between thinks.
#[derive(Clone, Copy)]
pub(crate) struct Body {
    pub react_at: f64,
    pub engaged_at: f64,
    pub first: FirstShot,
    pub strafe: Strafe,
    pub hesitate_until: f64,
    pub stop: bool,
    pub crouch: bool,
    pub cover: bool,
    tricks: [f64; 8],
    stranded: f64,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            react_at: 0.0,
            engaged_at: 0.0,
            first: FirstShot {
                at: f64::NAN,
                error: f64::NAN,
            },
            strafe: Strafe::default(),
            hesitate_until: f64::NEG_INFINITY,
            stop: false,
            crouch: false,
            cover: false,
            tricks: [0.0; 8],
            stranded: 0.0,
        }
    }
}

impl Body {
    /// `GSBotBrain._sense_seen`'s part of a sighting at `now`.
    pub(crate) fn saw(&mut self, seen: &Seen, now: f64) {
        let e = seen.events;
        if e & event::REACT != 0 {
            self.react_at = seen.react_at;
        }
        if e & event::ENGAGED != 0 {
            self.engaged_at = now;
            self.first = FirstShot {
                at: f64::NAN,
                error: f64::NAN,
            };
            self.stop = e & event::STOP != 0;
            self.crouch = e & event::CROUCH != 0;
            self.cover = e & event::COVER != 0;
            if e & event::HESITATE != 0 {
                self.hesitate_until = seen.hesitate_until;
            }
        }
    }
}

/// The intent as the steps build it, and what the script needs beside it.
struct Act {
    stage: f64,
    view: View,
    legs: Vec2,
    buttons: i64,
    state: i64,
    scene: i64,
    up: f64,
    counter: i64,
    style: [f64; 3],
    passed: f64,
    events: i64,
    what: f64,
    at: [f64; 3],
    look: [f64; 4],
    sidestep: Vec2,
}

impl Act {
    fn press(&mut self, button: i64, on: bool) {
        if on {
            self.buttons |= button;
        } else {
            self.buttons &= !button;
        }
    }
}

fn three(p: Vec3) -> [f64; 3] {
    [p.x as f64, p.y as f64, p.z as f64]
}

/// One think's arguments, read.
pub(crate) struct Asked<'a> {
    pub flags: i64,
    pub mode: i64,
    pub eye: Vector3,
    pub here: Vector3,
    pub velocity: Vector3,
    pub to: Vector3,
    pub a: Vector3,
    pub b: Vector3,
    pub c: Vector3,
    pub style_counter: i64,
    pub now: f64,
    pub dt: f64,
    pub projectile_speed: f64,
    pub health: f64,
    pub magazine: f64,
    /// The sight line and the target's eye, where the mind finds cover itself (else the script
    /// asks `style_hide`).
    pub cover: Option<(&'a Callable, Vector3)>,
}

impl GSSimBotMind {
    /// `GSBotBrain._fight`, on the way to a goal or not, then `GSBotStyle.after_fight`.
    fn body_fight(&mut self, q: &Asked, act: &mut Act) {
        act.events |= happened::BUSY;
        self.errand.plan.cancel();
        let b = self.body;
        let i = FightIn {
            eye: v3(q.eye),
            point: v3(q.a),
            velocity: v3(q.b),
            me_pos: v3(q.here),
            c_pos: v3(q.c),
            now: q.now,
            dt: q.dt,
            projectile_speed: q.projectile_speed,
            health: q.health,
            react_at: b.react_at,
            engaged_at: b.engaged_at,
            roll_stop: b.stop,
            roll_crouch: b.crouch,
            roll_cover: b.cover,
            hesitate_until: b.hesitate_until,
            push: false,
        };
        let (mut first, mut strafe) = (b.first, b.strafe);
        let (o, counter) = self.fight_step(i, &mut act.view, &mut first, &mut strafe, act.counter);
        if first.at.to_bits() != b.first.at.to_bits() {
            act.events |= happened::FIRST_SHOT;
        }
        self.body.first = first;
        self.body.strafe = strafe;
        act.counter = counter;
        act.press(press::FIRE, o.fire);
        act.press(press::CROUCH, o.crouch);
        act.press(press::JUMP, o.jump);
        act.legs = o.move_;
        act.state = if o.retreat {
            state::RETREAT
        } else {
            state::FIGHT
        };
        act.scene = match o.scene {
            2 => scene::FLEE,
            1 => scene::CLOSE,
            _ => 0,
        };
        act.up = q.c.y as f64 - q.here.y as f64;
        act.sidestep = o.sidestep;
        if q.flags & flag::GOING != 0 || (q.flags & flag::PRESS != 0 && !o.retreat) {
            // A flag carrier shoots on the move and keeps running home.
            act.press(press::CROUCH, false);
            match self.step_to(v3(q.here), v3(q.to)) {
                Some((dir, passed)) => {
                    act.legs = set_move(act.view.yaw, dir + o.sidestep);
                    act.passed = passed as f64;
                }
                None => {
                    act.stage = stage::GOING;
                    act.at = three(v3(q.to));
                }
            }
        } else if q.flags & flag::STYLE != 0 {
            self.body_styled(q, act, o.fire, o.retreat);
        }
    }

    fn body_styled(&mut self, q: &Asked, act: &mut Act, fired: bool, retreating: bool) {
        let yaw = act.view.yaw;
        let (mut what, mut legs, mut passed, mut to) =
            self.after_fight(q.here, q.c, yaw, q.now, fired, retreating, q.magazine);
        let mut counter = q.style_counter;
        if let (styled::HIDE | styled::HIDE_RELOAD, Some((los, eye))) = (what, q.cover) {
            let walkable = self.walkable.clone();
            let crouch = self.body.tricks[2];
            (what, legs, passed, to) = self.hide_from(
                &walkable,
                los,
                (q.here, q.c, eye),
                yaw,
                q.now,
                crouch,
                &mut counter,
            );
        }
        let (phase, begun) = self.style_told();
        act.style = [counter as f64, phase, begun];
        act.what = what;
        act.stage = match what {
            styled::WALK => stage::COVER_WALK,
            styled::HIDE => stage::HIDE,
            styled::HIDE_RELOAD => stage::HIDE_RELOAD,
            _ => stage::DONE,
        };
        act.at = three(to);
        if what == styled::RUSH {
            act.legs = legs;
            act.press(press::CROUCH, false);
            act.state = state::RUSH;
            act.scene = scene::CLOSE;
        } else if what != styled::NO {
            if what == styled::WALKED {
                act.legs = legs;
                act.passed = passed as f64;
            }
            act.press(press::CROUCH, false);
            act.state = state::COVER;
            act.scene = scene::FLEE;
        }
    }

    /// `GSBotBrain._act` with nobody in sight.
    fn body_calm(&mut self, q: &Asked, act: &mut Act) {
        if choose(&self.memory, q.now, self.calm.memory) != Kind::Roam {
            act.events |= happened::BUSY;
            self.errand.plan.cancel();
        }
        let (peeking, chasing) = (self.memory.peeking, self.memory.chase_sound);
        let r = self.calm_row(
            q.flags & (flag::STYLE | flag::TETHERED | flag::FETCH | flag::FREE | flag::PICK),
            q.mode,
            q.eye,
            q.here,
            q.b,
            q.to,
            q.a,
            act.view,
            q.now,
            q.dt,
            q.style_counter,
            act.counter,
        );
        act.what = r[0];
        act.style = [r[1], r[2], r[3]];
        if r[0] == 0.0 {
            act.stage = stage::ROAM;
        } else if r[0] == calm::VANTAGE {
            act.stage = stage::VANTAGE;
            act.at = [r[12], r[13], r[14]];
        } else if r[0] == calm::RECALLED {
            act.view = View {
                yaw: r[5],
                pitch: r[6],
            };
            let d = r[9] as i64;
            act.events |= d << happened::DID;
            act.press(press::THROW, d & did::THROW as i64 != 0);
            let search = r[4] == 1.0;
            act.state = if search { state::SEARCH } else { state::LISTEN };
            let chase = if search { !peeking } else { chasing };
            act.scene = if chase { scene::CHASE } else { scene::COVER };
            if d & did::LEGS as i64 != 0 {
                act.legs = Vec2::of(r[7], r[8]);
            } else if r[4] == 3.0 {
                let to = Vec3::new(r[10] as f32, r[11] as f32, r[12] as f32);
                if let Some((dir, passed)) = self.step_to(v3(q.here), to) {
                    act.legs = set_move(act.view.yaw, dir);
                    act.passed = passed as f64;
                } else {
                    act.stage = stage::LISTEN_WALK;
                    act.at = three(to);
                }
            }
        } else if r[0] == calm::FETCHED {
            let to = Vec3::new(r[4] as f32, r[5] as f32, r[6] as f32);
            act.state = state::PICKUP;
            let up = scale3(Vec3::new(0.0, 1.0, 0.0), 0.2);
            let [prediction, smooth, rate] = self.calm.turn;
            self.aim.look(
                &mut act.view,
                v3(q.eye),
                to + up,
                q.dt,
                prediction,
                smooth,
                rate,
            );
            if r[7] > 0.0 {
                act.press(press::USE, true);
            } else if let Some((dir, passed)) = self.step_to(v3(q.here), to) {
                act.legs = set_move(act.view.yaw, dir);
                act.passed = passed as f64;
            } else {
                act.stage = stage::LISTEN_WALK;
                act.at = three(to);
            }
        } else if r[0] == calm::ROAMED {
            act.view = View {
                yaw: r[4],
                pitch: r[5],
            };
            act.counter = r[6] as i64;
            act.legs = Vec2::of(r[7], r[8]);
            act.passed = r[9];
        } else {
            act.state = state::STYLES + r[11] as i64;
            let walks = r[0] == calm::WALKED || r[0] == calm::WALK;
            if walks {
                act.press(press::WALK, r[9] > 0.0);
            } else {
                act.press(press::CROUCH, r[10] > 0.0);
            }
            act.scene = if walks && act.state == state::COVER {
                scene::FLEE
            } else {
                scene::COVER
            };
            if r[0] == calm::WALK {
                act.stage = stage::STYLE_WALK;
                act.at = [r[12], r[13], r[14]];
                act.look = [r[15], r[16], r[17], r[18]];
            } else {
                act.view = View {
                    yaw: r[4],
                    pitch: r[5],
                };
                act.legs = Vec2::of(r[6], r[7]);
                if r[0] == calm::WALKED {
                    act.passed = r[8];
                }
            }
        }
    }

    /// `GSBotTricks.apply` and `GSBotUnstick.step` on a finished intent: the trick counts and
    /// the unstick's answer.
    fn body_finish(&mut self, q: &Asked, act: &mut Act) -> (i64, i64) {
        let has = |f: i64, bit: i64| if q.flags & f != 0 { bit } else { 0 };
        let down = |b: i64, bit: i64| if act.buttons & b != 0 { bit } else { 0 };
        let bits = act.scene
            | has(flag::GROUNDED, packed::IN_GROUNDED)
            | has(flag::WALL_RUNNING, packed::IN_WALL_RUNNING)
            | has(flag::AIR_JUMP_READY, packed::IN_AIR_JUMP_READY)
            | packed::IN_CAN_PROBE
            | down(press::JUMP, packed::IN_JUMP)
            | down(press::CROUCH, packed::IN_CROUCH);
        let input = Input {
            now: q.now,
            dt: q.dt,
            up: act.up,
            yaw: act.view.yaw,
            out_yaw: act.view.yaw,
            health: q.health,
            vel_x: q.velocity.x as f64,
            vel_z: q.velocity.z as f64,
            move_x: act.legs.x as f64,
            move_y: act.legs.y as f64,
            counter: act.counter,
            bits,
            profile: self.body.tricks,
        };
        let frees = q.flags & flag::FREES != 0;
        let mut r = self.trick.step(&input, self.brain_key);
        if r & packed::PROBE != 0 && frees {
            let (x, y) = self.trick.heading();
            let wall = self.wall_beside(v3(q.here), Vec2::of(x, y));
            r = self.trick.resume(wall, self.brain_key);
        }
        if r & packed::PROBE != 0 {
            act.stage = stage::WALL;
            return (0, 0);
        }
        if r & packed::MOVED != 0 {
            let (x, y) = self.trick.move_xy();
            act.legs = Vec2::of(x, y);
        }
        act.press(press::JUMP, r & packed::JUMP != 0);
        act.press(press::CROUCH, r & packed::CROUCH != 0);
        act.press(AIR_JUMP, r & packed::AIR_JUMP != 0);
        act.counter += r >> 32;
        let mut stuck = 0;
        if q.flags & flag::RIDING == 0 && !self.climbs_now() {
            // A duel strafes on the spot by design; only travelling can be stuck.
            let pushing = act.legs.length() as f64 > 0.3 && act.state != state::FIGHT;
            stuck = self
                .unstick
                .step(v3(q.here), pushing, q.now, true, self.body.stranded);
            if frees && stuck != 0 {
                self.free(q, act, stuck);
                stuck |= unstick::APPLIED;
            }
        }
        (r & 0xFFFF_FF00, stuck)
    }

    /// `GSBotBrain._stuck_act`: the unstick's answer onto the intent, and the road given up.
    fn free(&mut self, q: &Asked, act: &mut Act, stuck: i64) {
        let mut legs = Legs {
            moves: act.legs,
            ..Legs::default()
        };
        let mut stream = Stream::new(self.brain_key, act.counter);
        let near = |at| walkable_near(&self.walkable, at);
        unstick::free(
            stuck,
            v3(q.here),
            act.view.yaw,
            &mut legs,
            &mut stream,
            near,
        );
        act.counter = stream.counter;
        act.legs = legs.moves;
        if legs.jump {
            act.press(press::JUMP, true);
        }
        if legs.crouch {
            act.press(press::CROUCH, true);
        }
        if stuck & unstick::REPLAN != 0 {
            self.road.forget();
        }
    }
}

/// `GSBotIntentTable.AIR_JUMP`.
const AIR_JUMP: i64 = 16;

#[godot_api(secondary)]
impl GSSimBotMind {
    /// Takes the body's state over from the script: react_at, engaged_at, first_shot_at,
    /// first_shot_error, strafe, strafe_until, strafe_eased, hesitate_until, then the
    /// engagement's rolls (stops to shoot, crouches, backs off hurt). False, with nothing
    /// changed, for a row of another length.
    #[func]
    pub(crate) fn body_load(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotMind.body_load");
        let a = row.as_slice();
        if a.len() != BODY_LEN {
            godot_error!("GSSimBotMind.body_load: {} of {BODY_LEN}", a.len());
            return false;
        }
        self.body = Body {
            react_at: a[0],
            engaged_at: a[1],
            first: FirstShot {
                at: a[2],
                error: a[3],
            },
            strafe: Strafe {
                side: a[4],
                until: a[5],
                eased: a[6],
            },
            hesitate_until: a[7],
            stop: a[8] != 0.0,
            crouch: a[9] != 0.0,
            cover: a[10] != 0.0,
            ..self.body
        };
        true
    }

    /// The body's state in [`Self::body_load`]'s layout.
    #[func]
    pub(crate) fn body_state(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.body_state");
        let b = &self.body;
        let f = |x: bool| if x { 1.0 } else { 0.0 };
        PackedFloat64Array::from(
            &[
                b.react_at,
                b.engaged_at,
                b.first.at,
                b.first.error,
                b.strafe.side,
                b.strafe.until,
                b.strafe.eased,
                b.hesitate_until,
                f(b.stop),
                f(b.crouch),
                f(b.cover),
            ][..],
        )
    }

    /// The profile [`Self::think_act`] moves with; call it when a value changed: `tricks_step`'s
    /// 8, then the stranded interval (0: never).
    #[func]
    pub(crate) fn set_think(&mut self, rules: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotMind.set_think");
        let a = rules.as_slice();
        if a.len() != RULES_LEN {
            godot_error!("GSSimBotMind.set_think: {} of {RULES_LEN}", a.len());
            return false;
        }
        self.body.tricks.copy_from_slice(&a[..8]);
        self.body.stranded = a[8];
        true
    }

    /// One think's `_act`, tricks and unstick on the state this mind keeps. `flags`: `act_calm`'s
    /// 1, 2 and 4 (in a fight 1 lets the style have its say after it), 8 somebody is in sight,
    /// 16 it is on urgent business at `to`, 32 it presses on to `to`, 64 grounded, 128 wall
    /// running, 256 its air jump is ready, 512 a ride moves its legs (no unstick), 1024 its walks
    /// ask [`Self::set_ways`]' world, so 4 and 5 below never come up, 2048 it looks
    /// over [`Self::floor_load`]'s floor before roaming ([`Self::set_fetch`]). `a`, `b`, `c`:
    /// in a fight the point aimed at, the target's velocity and its position; else
    /// [`Self::roam`]'s `face` and how the target last seen moved. `io`: yaw, pitch, the brain
    /// stream's counter, the style's, now, dt, projectile speed, health, magazine.
    ///
    /// Returns 28 values: 0 what is left for the script (0 nothing; 1 it roams, 2 walks its
    /// style's way to the point, 3 walks to the sound, 4 walks to its goal, 5 walks to cover, 6
    /// looks for a vantage and asks again, 7 hides, 8 hides to reload, 9 answers the wall probe,
    /// `tricks_wall`; after any of them, 6 aside, the tricks but for 9 and the unstick are the
    /// script's too), 1 2 yaw and pitch, 3 4 the move, 5 the buttons (`GSBotIntentTable`'s bits),
    /// 6 the state by number, 7 the brain's counter, 8 9 10 the style's counter, phase and phases
    /// begun, 11 corners passed, 12 what happened (1 the first shot, 2 no picking up now,
    /// `recall::did` from 4 on, 64 a new route and 128 a ride as [`Self::walk_to`] tells them, 256
    /// the floor was looked over), 13 `unstick_step`'s answer (bit 40: on the intent already), 14 `tricks_step`'s counts, 15 what
    /// the calm or styled part chose, 16 the scene by number, 17 18 19 the point, 20 to 23 the
    /// look and its point, 24 25 the sidestep, 26 27 when the first shot went and how far off.
    /// Empty for a short `io`, with nothing changed.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn think_act(
        &mut self,
        flags: i64,
        mode: i64,
        eye: Vector3,
        here: Vector3,
        velocity: Vector3,
        to: Vector3,
        a: Vector3,
        b: Vector3,
        c: Vector3,
        io: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.think_act");
        let &[
            yaw,
            pitch,
            counter,
            style_counter,
            now,
            dt,
            projectile_speed,
            health,
            magazine,
        ] = io.as_slice()
        else {
            godot_error!("GSSimBotMind.think_act: {} of {IO_LEN}", io.len());
            return PackedFloat64Array::new();
        };
        let q = Asked {
            flags,
            mode,
            eye,
            here,
            velocity,
            to,
            a,
            b,
            c,
            style_counter: style_counter as i64,
            now,
            dt,
            projectile_speed,
            health,
            magazine,
            cover: None,
        };
        let row = self.think_core(&q, yaw, pitch, counter, style_counter);
        PackedFloat64Array::from(&row[..])
    }
}

impl GSSimBotMind {
    /// [`Self::think_act`] on plain data, for it and the batched think (`think_all`).
    pub(crate) fn think_core(
        &mut self,
        q: &Asked,
        yaw: f64,
        pitch: f64,
        counter: f64,
        style_counter: f64,
    ) -> [f64; ROW_LEN] {
        let mut act = Act {
            stage: stage::DONE,
            view: View { yaw, pitch },
            legs: Vec2::ZERO,
            buttons: 0,
            state: 0,
            scene: scene::ROAM,
            up: 0.0,
            counter: counter as i64,
            style: [style_counter, self.style.phase as f64, 0.0],
            passed: 0.0,
            events: 0,
            what: 0.0,
            at: [0.0; 3],
            look: [0.0; 4],
            sidestep: Vec2::ZERO,
        };
        self.errand.looked = false;
        self.ways_open(
            q.flags & flag::WAYS != 0,
            q.flags & flag::RIDING != 0,
            q.now,
        );
        if q.flags & flag::SEEN != 0 {
            self.body_fight(q, &mut act);
        } else {
            self.body_calm(q, &mut act);
        }
        let (counts, stuck) = if act.stage == stage::DONE && q.flags & flag::ACT_ONLY == 0 {
            self.body_finish(q, &mut act)
        } else {
            (0, 0)
        };
        act.events |= self.ways_close();
        if self.errand.looked {
            act.events |= happened::LOOKED;
        }
        [
            act.stage,
            act.view.yaw,
            act.view.pitch,
            act.legs.x as f64,
            act.legs.y as f64,
            act.buttons as f64,
            act.state as f64,
            act.counter as f64,
            act.style[0],
            act.style[1],
            act.style[2],
            act.passed,
            act.events as f64,
            stuck as f64,
            counts as f64,
            act.what,
            act.scene as f64,
            act.at[0],
            act.at[1],
            act.at[2],
            act.look[0],
            act.look[1],
            act.look[2],
            act.look[3],
            act.sidestep.x as f64,
            act.sidestep.y as f64,
            self.body.first.at,
            self.body.first.error,
        ]
    }
}
