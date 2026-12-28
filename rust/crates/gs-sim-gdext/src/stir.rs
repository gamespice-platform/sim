//! Hearing that a body at rest stirred, so nobody has to ask hundreds of them every tick. The
//! engine emits `sleeping_state_changed` when something in the world wakes a body; who wakes, moves
//! or hides one by hand emits it with [`tell`], as the engine then stays silent.

use godot::classes::RigidBody3D;
use godot::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const SIGNAL: &str = "sleeping_state_changed";

/// Set when the body it watches stirs.
pub(crate) struct Stir(Arc<AtomicBool>);

impl Stir {
    /// Starts out set.
    pub fn of(body: &Gd<RigidBody3D>) -> Self {
        let flag = Arc::new(AtomicBool::new(true));
        let set = flag.clone();
        body.clone().connect(
            SIGNAL,
            &Callable::from_fn("gs_sim_stir", move |_| set.store(true, Ordering::Relaxed)),
        );
        Self(flag)
    }

    /// Whether it stirred since the last call.
    pub fn take(&self) -> bool {
        self.0.load(Ordering::Relaxed) && self.0.swap(false, Ordering::Relaxed)
    }
}

#[cfg(feature = "prop_field")]
pub(crate) fn tell(body: &mut Gd<RigidBody3D>) {
    body.emit_signal(SIGNAL, &[]);
}
