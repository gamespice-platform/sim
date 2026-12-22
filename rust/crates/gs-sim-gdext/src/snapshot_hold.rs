//! `GSSimSnapshotHold`: the snapshots one poll brought, of which only the newest tick's are
//! decoded. Fatal Contact's `FcNetLink._flush_held` is the fallback and the specification.

use std::cell::RefCell;

use godot::prelude::*;
use gs_sim_snapshot::hold::Hold;

struct Payload(PackedByteArray);

impl AsRef<[u8]> for Payload {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSnapshotHold {
    held: RefCell<Hold<Payload>>,
    dropped: std::cell::Cell<i64>,
}

#[godot_api]
impl GSSimSnapshotHold {
    /// Holds a received snapshot. True when it is the first since [method take]: the caller then
    /// queues its flush.
    #[func]
    fn hold(&self, payload: PackedByteArray) -> bool {
        crate::calls::hit("GSSimSnapshotHold.hold");
        self.held.borrow_mut().push(Payload(payload))
    }

    /// The newest tick's snapshots in arrival order; nothing is held after it.
    #[func]
    fn take(&self) -> Array<PackedByteArray> {
        crate::calls::hit("GSSimSnapshotHold.take");
        let (parts, dropped) = self.held.borrow_mut().take();
        self.dropped.set(self.dropped.get() + dropped);
        parts.iter().map(|p| p.0.clone()).collect()
    }

    /// Snapshots of an older tick never handed back, since the start.
    #[func]
    fn dropped(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotHold.dropped");
        self.dropped.get()
    }
}
