//! The shots of a tick in spans, so that a script can resolve some of its own in between.

use crate::world::{Bodies, GSSimWorld};
use godot::prelude::*;
use gs_sim_world::Field;

impl GSSimWorld {
    /// Resolves the shots from `from` up to and without `until`; the one the script has to, or -1.
    pub(crate) fn resolve(&mut self, from: usize, until: usize) -> i64 {
        let Some(mut state) = self.state.clone() else {
            return -1;
        };
        let Some(motor) = state.bind().motor.clone() else {
            return -1;
        };
        let views = self.views(from, until);
        let screens = self.screens(&views);
        self.walls.ready();
        let bodies = Bodies(motor.bind());
        let mut table = state.bind_mut();
        let mut field = Field {
            site: &bodies,
            shown: &screens,
            rings: &self.rings,
            walls: &mut self.walls,
            tick: self.tick,
        };
        self.world
            .shots_until(from, until, &mut table.states, &mut field)
            .map_or(-1, |i| i as i64)
    }
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// [method shots] up to and without shot [param until], where a shot of the script's own comes in between. Send
    /// everybody's vitals again ([method set_vitals]) before the next span when the script's shot may have hurt.
    #[func]
    fn shots_until(&mut self, from: i64, until: i64) -> i64 {
        crate::calls::hit("GSSimWorld.shots_until");
        self.resolve(from.max(0) as usize, until.max(0) as usize)
    }
}
