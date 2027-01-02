//! What `GSBotGoal` extends: the fields a bot's native row is made from, whose every change tells the bot's seat.
// scripts read these properties by their underscore names
#![allow(non_snake_case)]

use crate::bot_seats::GSSimBotSeat;
use godot::prelude::*;

/// The part of a bot's job its row holds. A write that changes nothing tells nobody.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotGoalState {
    /// The seat of the brain this serves, told of every change its row was made from; null without one.
    #[var]
    row_seat: Option<Gd<GSSimBotSeat>>,
    #[var(set = set_dest)]
    #[init(val = Vector3::INF)]
    pub(crate) dest: Vector3,
    /// Carrying a flag: nothing but enemies in its face distracts it.
    #[var(set = set_urgent)]
    #[init(val = false)]
    pub(crate) urgent: bool,
    /// Where `leash` is measured from; INF for no leash.
    #[var(set = set_anchor)]
    #[init(val = Vector3::INF)]
    pub(crate) anchor: Vector3,
    #[var(set = set_leash)]
    #[init(val = f64::INFINITY)]
    pub(crate) leash: f64,
    /// Where an arrived bot looks while it holds; INF to look about.
    #[var(set = set_face)]
    #[init(val = Vector3::INF)]
    pub(crate) face: Vector3,
    /// When the job is planned again.
    #[var(rename = _next, set = set_next)]
    #[init(val = f64::NEG_INFINITY)]
    pub(crate) next: f64,
}

#[godot_api]
impl GSSimBotGoalState {
    #[func]
    fn set_dest(&mut self, value: Vector3) {
        crate::calls::hit("GSSimBotGoalState.set_dest");
        if self.dest != value {
            self.dest = value;
            self.changed();
        }
    }

    #[func]
    fn set_urgent(&mut self, value: bool) {
        crate::calls::hit("GSSimBotGoalState.set_urgent");
        if self.urgent != value {
            self.urgent = value;
            self.changed();
        }
    }

    #[func]
    fn set_anchor(&mut self, value: Vector3) {
        crate::calls::hit("GSSimBotGoalState.set_anchor");
        if self.anchor != value {
            self.anchor = value;
            self.changed();
        }
    }

    #[func]
    fn set_leash(&mut self, value: f64) {
        crate::calls::hit("GSSimBotGoalState.set_leash");
        if self.leash != value {
            self.leash = value;
            self.changed();
        }
    }

    #[func]
    fn set_face(&mut self, value: Vector3) {
        crate::calls::hit("GSSimBotGoalState.set_face");
        if self.face != value {
            self.face = value;
            self.changed();
        }
    }

    #[func]
    fn set_next(&mut self, value: f64) {
        crate::calls::hit("GSSimBotGoalState.set_next");
        if self.next != value {
            self.next = value;
            self.changed();
        }
    }
}

impl GSSimBotGoalState {
    fn changed(&self) {
        if let Some(seat) = &self.row_seat {
            seat.bind().row_touch();
        }
    }
}
