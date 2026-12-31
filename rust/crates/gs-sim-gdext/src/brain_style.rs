//! `GSSimBotMind` play style: GSBotStyle's phases (`gs_sim_brain::style`) with their legs on
//! [`GSSimBotMind::road_load`]'s route and their look. Sight and the walkable snap are the
//! callables handed in; the rest asks the engine nothing.

use crate::brain::{GSSimBotMind, direct_conf, v3};
use godot::prelude::*;
use gs_sim_brain::act;
use gs_sim_brain::aim::View;
use gs_sim_brain::fight::set_move;
use gs_sim_brain::memory::{NOWHERE, event};
use gs_sim_brain::num::{Stream, Vec2, Vec3};
use gs_sim_brain::places::P;
use gs_sim_brain::style::{After, Fought, Lead, Look, Row, Style};

/// What the script does with an answer ([`GSSimBotMind::style_lead`]).
pub(crate) mod code {
    pub const NO: f64 = 0.0;
    pub const WALKED: f64 = 1.0;
    pub const VANTAGE: f64 = 2.0;
    pub const WALK: f64 = 3.0;
    pub const STOOD: f64 = 4.0;
    pub const HIDE: f64 = 5.0;
    pub const HIDE_RELOAD: f64 = 6.0;
    pub const RUSH: f64 = 7.0;
}

fn arr(v: Vector3) -> P {
    [v.x, v.y, v.z]
}

fn vec(p: P) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

fn flag(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

impl GSSimBotMind {
    /// [`Self::style_lead`]'s answer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lead_row(
        &mut self,
        eye: Vec3,
        at: Vec3,
        mut v: View,
        now: f64,
        dt: f64,
        free: bool,
        counter: i64,
        turn: [f64; 3],
    ) -> [f64; 19] {
        let mut rng = Stream::new(self.style_key, counter);
        let lead = self.style.lead(
            &self.style_row,
            &self.memory,
            at,
            eye,
            now,
            free,
            self.me.0,
            &mut rng,
        );
        let mut a = [0.0; 19];
        a[1] = rng.counter as f64;
        (a[2], a[3]) = self.style_told();
        let yaw = v.yaw;
        let mut aimed = None;
        match lead {
            Lead::No => a[0] = code::NO,
            Lead::Vantage(away) => {
                a[0] = code::VANTAGE;
                (a[12], a[13], a[14]) = (away.x as f64, away.y as f64, away.z as f64);
            }
            Lead::Go {
                to,
                quiet,
                look,
                state,
            } => {
                a[9] = flag(quiet);
                a[11] = state as f64;
                (a[12], a[13], a[14]) = (to.x as f64, to.y as f64, to.z as f64);
                if let Some((dir, passed)) = self.step_to(at, to) {
                    a[0] = code::WALKED;
                    // By the view it had: the look comes after.
                    let legs = set_move(yaw, dir);
                    (a[6], a[7]) = (legs.x as f64, legs.y as f64);
                    a[8] = passed as f64;
                    aimed = match look {
                        Look::At(point) => Some(point),
                        Look::Along => Some(eye + Vec3::new(dir.x, 0.0, dir.y)),
                        Look::Keep | Look::Drift => None,
                    };
                } else {
                    a[0] = code::WALK;
                    match look {
                        Look::At(p) => {
                            a[15] = 1.0;
                            (a[16], a[17], a[18]) = (p.x as f64, p.y as f64, p.z as f64);
                        }
                        Look::Along => a[15] = 2.0,
                        Look::Keep | Look::Drift => {}
                    }
                }
            }
            Lead::Stand { look, state } => {
                a[0] = code::STOOD;
                a[10] = flag(self.style.hold_crouch);
                a[11] = state as f64;
                match look {
                    Look::At(point) => aimed = Some(point),
                    Look::Drift => {
                        let inp = act::Input {
                            mode: act::mode::DRIFT,
                            eye,
                            at: (f64::NAN, 0.0),
                            now,
                            dt,
                            id: self.me.0,
                            glance: 0.0,
                            turn,
                            rate: 15.0,
                        };
                        // Drifting draws nothing.
                        let mut unused = 0;
                        act::step(
                            &mut self.aim,
                            &mut v,
                            &mut self.glance,
                            &mut unused,
                            &inp,
                            self.brain_key,
                        );
                    }
                    Look::Along | Look::Keep => {}
                }
            }
        }
        if let Some(point) = aimed {
            self.aim
                .look(&mut v, eye, point, dt, turn[0], turn[1], turn[2]);
        }
        (a[4], a[5]) = (v.yaw, v.pitch);
        a
    }

    /// `GSBotStyle.after_fight`: a [`code`], the move, corners passed, the point.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn after_fight(
        &mut self,
        here: Vector3,
        threat: Vector3,
        yaw: f64,
        now: f64,
        fired: bool,
        retreating: bool,
        magazine: f64,
    ) -> (f64, Vec2, usize, Vec3) {
        let fought = Fought {
            here: v3(here),
            threat: v3(threat),
            now,
            fired,
            retreating,
            magazine,
        };
        let reload = self.style.reload_hide;
        match self.style.after_fight(&self.style_row, &fought) {
            After::Keep => (code::NO, Vec2::ZERO, 0, NOWHERE),
            After::Go(to) => {
                let (what, legs, passed) = self.style_legs(here, to, yaw);
                (what, legs, passed, to)
            }
            After::Hide if reload && !self.style.reload_hide => {
                (code::HIDE_RELOAD, Vec2::ZERO, 0, NOWHERE)
            }
            After::Hide => (code::HIDE, Vec2::ZERO, 0, NOWHERE),
            After::Rush(dir) => (code::RUSH, set_move(yaw, dir), 0, NOWHERE),
        }
    }

    /// The phase and the phases begun since last told.
    pub(crate) fn style_told(&mut self) -> (f64, f64) {
        let begun = std::mem::take(&mut self.style.begun);
        (self.style.phase as f64, begun as f64)
    }

    /// The legs of a fight answer: code, move x y, corners passed. Without a route to `to` the
    /// script walks.
    pub(crate) fn style_legs(&mut self, here: Vector3, to: Vec3, yaw: f64) -> (f64, Vec2, usize) {
        match self.step_to(v3(here), to) {
            Some((dir, passed)) => (code::WALKED, set_move(yaw, dir), passed),
            None => (code::WALK, Vec2::ZERO, 0),
        }
    }

    fn fight_answer(
        &mut self,
        what: f64,
        counter: i64,
        legs: Vec2,
        passed: usize,
        to: Vec3,
    ) -> PackedFloat64Array {
        let (phase, begun) = self.style_told();
        PackedFloat64Array::from(
            &[
                what,
                counter as f64,
                phase,
                begun,
                legs.x as f64,
                legs.y as f64,
                passed as f64,
                to.x as f64,
                to.y as f64,
                to.z as f64,
            ][..],
        )
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// The script's style state ([`Style::to_row`]'s 26 numbers) and its stream's key. False,
    /// with nothing changed, for a row of another length.
    #[func]
    pub(crate) fn style_load(&mut self, state: PackedFloat64Array, key: i64) -> bool {
        crate::calls::hit("GSSimBotMind.style_load");
        let Some(style) = Style::from_row(state.as_slice()) else {
            return false;
        };
        self.style = style;
        self.style_key = key;
        true
    }

    /// The state [`Self::style_load`] takes, to carry on in script.
    #[func]
    pub(crate) fn style_state(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.style_state");
        PackedFloat64Array::from(&self.style.to_row()[..])
    }

    /// The style row in play: fight (0 duel, 1 peek, 2 rush), camp, the spans peek, hide and
    /// patience (low and high, high NaN for a constant), reposition, sneak, flank,
    /// cover_reload, crouch. False, with nothing changed, for another length.
    #[func]
    pub(crate) fn style_row(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotMind.style_row");
        let Some(row) = Row::from_row(row.as_slice()) else {
            return false;
        };
        self.style_row = row;
        true
    }

    /// `GSBotStyle.engage` of an active style: the stream's new counter.
    #[func]
    pub(crate) fn style_engage(&mut self, counter: i64) -> i64 {
        crate::calls::hit("GSSimBotMind.style_engage");
        self.style_sensed(event::ENGAGED, counter)
    }

    /// `GSBotStyle.on_kill` of an active style.
    #[func]
    pub(crate) fn style_kill(&mut self) {
        crate::calls::hit("GSSimBotMind.style_kill");
        self.style_sensed(event::DOWN, 0);
    }

    /// `GSBotStyle.lead` in a world, with its legs and look, on the loaded route and the
    /// memory. Returns 0 what (0 no phase has this tick, 1 it walked, 2 a vantage is wanted
    /// away from x y z: ask [`Self::style_vantage`] and on true lead again, else no phase, 3
    /// the script walks to x y z and looks, 4 it stood), 1 the style stream's counter, 2 the
    /// phase, 3 a bit per phase begun, 4 yaw, 5 pitch, 6 7 the move, 8 corners passed, 9 walk
    /// quietly, 10 crouch (when it stood), 11 the state, 12-14 x y z, and for 3 the look: 15
    /// its kind (0 none, 1 at the point 16-18, 2 along the legs).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn style_lead(
        &mut self,
        eye: Vector3,
        here: Vector3,
        yaw: f64,
        pitch: f64,
        now: f64,
        dt: f64,
        free: bool,
        counter: i64,
        prediction: f64,
        turn_smooth: f64,
        turn_rate: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.style_lead");
        let turn = [prediction, turn_smooth, turn_rate];
        let view = View { yaw, pitch };
        let a = self.lead_row(v3(eye), v3(here), view, now, dt, free, counter, turn);
        PackedFloat64Array::from(&a[..])
    }

    /// `GSBotStyle._to_vantage` over the world's waypoints: whether a phase was begun, the
    /// counter, the phase, the phases begun. `los` as in `perceive`.
    #[func]
    pub(crate) fn style_vantage(
        &mut self,
        points: PackedVector3Array,
        los: Callable,
        here: Vector3,
        away_from: Vector3,
        now: f64,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.style_vantage");
        let mut rng = Stream::new(self.style_key, counter);
        let points: Vec<P> = points.as_slice().iter().map(|&p| arr(p)).collect();
        let direct = direct_conf(&los);
        let query = &mut self.query;
        let found = self.style.to_vantage(
            &self.style_row,
            v3(here),
            v3(away_from),
            &points,
            now,
            &mut rng,
            |from, to| match &direct {
                Some(conf) => conf.clear(query, vec(from), vec(to)),
                None => los
                    .call(&[vec(from).to_variant(), vec(to).to_variant()])
                    .booleanize(),
            },
        );
        let (phase, begun) = self.style_told();
        PackedFloat64Array::from(&[flag(found), rng.counter as f64, phase, begun][..])
    }

    /// `GSBotStyle.after_fight` in a world. Returns 0 what (0 the fight's legs stand, 1 it
    /// walked to its cover, 3 the script walks to x y z, 5 it hides now and 6 hides to reload:
    /// ask [`Self::style_hide`], 7 it rushes), 1 the counter, 2 the phase, 3 a bit per phase
    /// begun, 4 5 the move, 6 corners passed, 7-9 x y z.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn style_after_fight(
        &mut self,
        here: Vector3,
        threat: Vector3,
        yaw: f64,
        now: f64,
        fired: bool,
        retreating: bool,
        magazine: f64,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.style_after_fight");
        let (what, legs, passed, to) =
            self.after_fight(here, threat, yaw, now, fired, retreating, magazine);
        self.fight_answer(what, counter, legs, passed, to)
    }

    /// `GSBotStyle._hide` from the threat at `threat` whose eye is `threat_eye`: 1 or 3 in
    /// [`Self::style_after_fight`]'s layout. `walkable` is `(at) -> Vector3` or an empty
    /// callable for a game with none; `los` as in `perceive`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn style_hide(
        &mut self,
        walkable: Callable,
        los: Callable,
        here: Vector3,
        threat: Vector3,
        threat_eye: Vector3,
        yaw: f64,
        now: f64,
        cover_crouch: f64,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.style_hide");
        let mut counter = counter;
        let who = (here, threat, threat_eye);
        let (what, legs, passed, to) =
            self.hide_from(&walkable, &los, who, yaw, now, cover_crouch, &mut counter);
        self.fight_answer(what, counter, legs, passed, to)
    }
}

impl GSSimBotMind {
    /// [`Self::style_hide`] on plain data, for it and the batched think: from the bot at `here`, the
    /// threat's position and its eye. Leaves the stream's new counter in `counter`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hide_from(
        &mut self,
        walkable: &Callable,
        los: &Callable,
        (here, threat, threat_eye): (Vector3, Vector3, Vector3),
        yaw: f64,
        now: f64,
        cover_crouch: f64,
        counter: &mut i64,
    ) -> (f64, Vec2, usize, Vec3) {
        let mut rng = Stream::new(self.style_key, *counter);
        let direct = direct_conf(los);
        let query = &mut self.query;
        self.style.hide(
            &self.style_row,
            v3(here),
            v3(threat),
            now,
            cover_crouch,
            &mut rng,
            walkable.is_valid(),
            |at| {
                if walkable.method_name() == Some(StringName::from("walkable_near"))
                    && let Some(mut world) = walkable.object()
                {
                    return arr(crate::gs_bot::world::walkable(&mut world, vec(at)));
                }
                walkable
                    .call(&[vec(at).to_variant()])
                    .try_to::<Vector3>()
                    .map_or([f32::INFINITY; 3], arr)
            },
            |spot| match &direct {
                Some(conf) => conf.clear(query, threat_eye, vec(spot)),
                None => los
                    .call(&[threat_eye.to_variant(), vec(spot).to_variant()])
                    .booleanize(),
            },
        );
        let to = self.style.spot;
        *counter = rng.counter;
        let (what, legs, passed) = self.style_legs(here, to, yaw);
        (what, legs, passed, to)
    }

    /// What [`event::ENGAGED`] and [`event::DOWN`] do to an active style: the stream's new counter.
    pub(crate) fn style_sensed(&mut self, events: u32, counter: i64) -> i64 {
        if events & event::DOWN != 0 {
            self.style.killed = true;
        }
        if events & event::ENGAGED == 0 {
            return counter;
        }
        let mut rng = Stream::new(self.style_key, counter);
        self.style.engage(&self.style_row, &mut rng);
        rng.counter
    }
}
