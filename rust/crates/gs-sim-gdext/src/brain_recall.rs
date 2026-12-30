//! `GSSimBotMind` with nobody in sight: searching for a lost target, listening to a sound, and
//! picking the next place to walk to, on the memory the mind keeps (`gs_sim_brain::recall`).

use crate::brain::{GSSimBotMind, v3};
use godot::prelude::*;
use gs_sim_brain::Stream;
use gs_sim_brain::aim::View;
use gs_sim_brain::recall::{Input, Kind, Pick, hunt, noise_at, recall, waypoint};

/// What [`GSSimBotMind::waypoint`] answers first.
mod picked {
    pub const NOWHERE: f64 = 0.0;
    pub const PLACE: f64 = 1.0;
    pub const KNOWN: f64 = 2.0;
    pub const HUNT: f64 = 3.0;
}

fn pick_out(pick: Pick, counter: i64) -> PackedFloat64Array {
    let (what, at) = match pick {
        Pick::Nowhere => (picked::NOWHERE, None),
        Pick::Place(at) => (picked::PLACE, Some(at)),
        Pick::Known(at) => (picked::KNOWN, Some(at)),
        Pick::Hunt => (picked::HUNT, None),
    };
    let [x, y, z] = at.map_or([0.0; 3], |p| [p.x as f64, p.y as f64, p.z as f64]);
    PackedFloat64Array::from(&[what, counter as f64, x, y, z][..])
}

impl GSSimBotMind {
    /// What the memory calls for, and [`Self::recall`]'s answer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn recall_row(
        &mut self,
        eye: Vector3,
        here: Vector3,
        seen_vel: Vector3,
        mut view: View,
        now: f64,
        dt: f64,
        memory: f64,
        turn: [f64; 3],
    ) -> (Kind, [f64; 9]) {
        let inp = Input {
            eye: v3(eye),
            here: v3(here),
            seen_vel: v3(seen_vel),
            now,
            dt,
            memory,
            turn,
        };
        let r = recall(&mut self.memory, &mut self.aim, &mut view, &inp);
        let what = match r.kind {
            Kind::Roam => 0.0,
            Kind::Search => 1.0,
            Kind::Listen => 2.0,
            Kind::ListenWalk => 3.0,
        };
        let at = noise_at(&self.memory);
        let row = [
            what,
            view.yaw,
            view.pitch,
            r.legs.x as f64,
            r.legs.y as f64,
            r.did as f64,
            at.x as f64,
            at.y as f64,
            at.z as f64,
        ];
        (r.kind, row)
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// `GSBotBrain`'s `_search` or `_listen`, whichever its memory calls for, with the turn.
    /// `seen_vel` is how the target moved when last seen, `memory` the profile's. Returns what
    /// (0 roam and nothing changed, 1 search, 2 listen, 3 listen and walk to the point), yaw,
    /// pitch, move x and y, the `recall::did` bits and the point's x, y, z.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn recall(
        &mut self,
        eye: Vector3,
        here: Vector3,
        seen_vel: Vector3,
        yaw: f64,
        pitch: f64,
        now: f64,
        dt: f64,
        memory: f64,
        prediction: f64,
        turn_smooth: f64,
        turn_rate: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.recall");
        let turn = [prediction, turn_smooth, turn_rate];
        let view = View { yaw, pitch };
        let (_, row) = self.recall_row(eye, here, seen_vel, view, now, dt, memory, turn);
        PackedFloat64Array::from(&row[..])
    }

    /// `GSBotBrain._pick_waypoint` over `points`: [what, counter, x, y, z], what 0 nowhere, 1 a
    /// place, 2 the place nearest the known enemy (now forgotten), 3 the bot hunts: ask
    /// [`Self::waypoint_hunt`] with the nearest enemy.
    #[func]
    pub(crate) fn waypoint(
        &mut self,
        points: PackedVector3Array,
        here: Vector3,
        map_knowledge: f64,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.waypoint");
        let mut rng = Stream::new(self.brain_key, counter);
        let points: Vec<_> = points.as_slice().iter().map(|&p| v3(p)).collect();
        let pick = waypoint(&mut self.memory, &points, v3(here), map_knowledge, &mut rng);
        pick_out(pick, rng.counter)
    }

    /// The rest of a hunt: [`Self::waypoint`]'s answer for the nearest enemy at `prey`, or
    /// `Vector3.INF` for none alive.
    #[func]
    pub(crate) fn waypoint_hunt(
        &self,
        points: PackedVector3Array,
        here: Vector3,
        prey: Vector3,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.waypoint_hunt");
        let mut rng = Stream::new(self.brain_key, counter);
        let points: Vec<_> = points.as_slice().iter().map(|&p| v3(p)).collect();
        let pick = hunt(&points, v3(here), v3(prey), &mut rng);
        pick_out(pick, rng.counter)
    }
}
