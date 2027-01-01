//! `GSSimAudioFrame`: a sound manager's drawn frame (`GSAudioManager`), from a node of its own: the voices that ended are
//! let go, then the player pool is filled a slice further.

use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::audio_desk::GSSimAudioDesk;
use crate::names::{names, read_dict};

names!(Names {
    prewarm_kinds = "_prewarm_kinds",
});

/// One manager and the desk that starts its sounds.
pub(crate) struct Reaper {
    pub(crate) desk: Gd<GSSimAudioDesk>,
    pub(crate) manager: Gd<Node>,
    k: Names,
}

impl Reaper {
    pub(crate) fn new(desk: Gd<GSSimAudioDesk>, manager: Gd<Node>) -> Self {
        Self {
            desk,
            manager,
            k: Names::default(),
        }
    }

    /// Without the reaping the counts never fall and a manager soon refuses everything.
    pub(crate) fn step(&mut self) {
        self.desk.bind().reap();
        if !read_dict(&self.manager, &self.k.prewarm_kinds).is_empty() {
            crate::audio_desk::pool::prewarm_step(&self.manager);
        }
    }
}

/// The manager's child: it stops with the manager when the tree is paused.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimAudioFrame {
    of: Option<Reaper>,
}

#[godot_api]
impl GSSimAudioFrame {
    #[func]
    fn watch(&mut self, desk: Gd<GSSimAudioDesk>, manager: Gd<Node>) {
        crate::calls::hit("GSSimAudioFrame.watch");
        self.of = Some(Reaper::new(desk, manager));
    }

    /// One frame now, for a suite or a bench that draws none.
    #[func]
    fn advance(&mut self) {
        crate::calls::hit("GSSimAudioFrame.advance");
        if let Some(of) = self.of.as_mut().filter(|of| of.manager.is_instance_valid()) {
            of.step();
        }
    }
}

#[godot_api]
impl INode for GSSimAudioFrame {
    fn process(&mut self, _delta: f64) {
        self.advance();
    }
}
