//! `GSSimMedievalFrame`: the drawn frame of a held weapon or a loosed arrow, from a node of its own under it.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::Node3D;
use godot::prelude::*;

use super::{flight, held};

/// Which of the two its parent is.
#[derive(Clone, Copy, Default)]
enum Of {
    #[default]
    Held,
    Flight,
}

/// Steps its parent every drawn frame. A view stepped by hand turns this node's processing off.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimMedievalFrame {
    of: Of,
    base: Base<Node>,
}

#[godot_api]
impl GSSimMedievalFrame {
    /// The frames of the `ZzMedievalHeld` this is added to.
    #[func]
    fn of_held() -> Gd<Node> {
        crate::calls::hit("GSSimMedievalFrame.of_held");
        Self::named(Of::Held)
    }

    /// The frames of the `ZzProjectileFlight` this is added to.
    #[func]
    fn of_flight() -> Gd<Node> {
        crate::calls::hit("GSSimMedievalFrame.of_flight");
        Self::named(Of::Flight)
    }
}

impl GSSimMedievalFrame {
    fn named(of: Of) -> Gd<Node> {
        let mut made = Self::new_alloc();
        made.bind_mut().of = of;
        made.set_name("Frame");
        made.upcast()
    }
}

#[godot_api]
impl INode for GSSimMedievalFrame {
    fn process(&mut self, delta: f64) {
        let of = self.of;
        let parent = self.base().get_parent();
        let Some(view) = parent.and_then(|p| p.try_cast::<Node3D>().ok()) else {
            return;
        };
        // A listener of the view's signals may turn this node off.
        let _free = self.base_mut();
        match of {
            Of::Held => held::frame(view, delta),
            Of::Flight => flight::frame(view, delta),
        }
    }
}
