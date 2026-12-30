//! `GSSimFcAudioFrame`: Fatal Contact's sound frame (`FcAudioManager`): GameSpice Audio's, the far one-shots limited while the
//! solo game is behind wall-clock time, and what the frame's sounds cost charged to `arena.audio`.

use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::audio_desk::GSSimAudioDesk;
use crate::audio_frame::Reaper;
use crate::fc_tick::{float, probe::Probe};
use crate::names::{names, write};

names!(Names {
    shed_far_per_frame,
    shed_now,
    shed_on = "SHED_ON",
});

struct Of {
    reaper: Reaper,
    probe: Gd<Object>,
    /// `FcTickBudget`.
    budget: Gd<Object>,
    far_per_frame: i64,
    k: Names,
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcAudioFrame {
    of: Option<Of>,
}

#[godot_api]
impl GSSimFcAudioFrame {
    /// [param far_per_frame]: how many far one-shots a frame may start while the game is behind.
    #[func]
    fn watch(
        &mut self,
        desk: Gd<GSSimAudioDesk>,
        manager: Gd<Node>,
        probe: Gd<Object>,
        budget: Gd<Object>,
        far_per_frame: i64,
    ) {
        self.of = Some(Of {
            reaper: Reaper::new(desk, manager),
            probe,
            budget,
            far_per_frame,
            k: Names::default(),
        });
    }

    /// One frame now, for a suite that draws none.
    #[func]
    fn advance(&mut self) {
        crate::calls::hit("GSSimFcAudioFrame.advance");
        let live = |of: &&mut Of| of.reaper.manager.is_instance_valid();
        let Some(of) = self.of.as_mut().filter(live) else {
            return;
        };
        let since = Probe::now();
        of.reaper.step();
        let behind = float(&of.budget.get(&of.k.shed_now)) >= float(&of.budget.get(&of.k.shed_on));
        let far = if behind { of.far_per_frame } else { 0 };
        write(&mut of.reaper.manager, &of.k.shed_far_per_frame, far);
        // The frame's starts, by the desk's clock: charged as if they had begun that much earlier.
        let started = of.reaper.desk.bind().take_spent_usec();
        Probe::new(of.probe.clone()).add("audio", since - started);
    }
}

#[godot_api]
impl INode for GSSimFcAudioFrame {
    fn process(&mut self, _delta: f64) {
        self.advance();
    }
}
