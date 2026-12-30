//! `GSSimSnapshotHold`: the snapshots one poll brought, of which only the newest tick's are
//! decoded. Fatal Contact's `FcNetLink` holds one.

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
    last_msec: std::cell::Cell<u64>,
    stall_frame: std::cell::Cell<i64>,
}

#[godot_api]
impl GSSimSnapshotHold {
    /// Holds a received snapshot. True when it is the first since [method take]: the caller then
    /// queues its flush.
    #[func]
    pub(crate) fn hold(&self, payload: PackedByteArray) -> bool {
        crate::calls::hit("GSSimSnapshotHold.hold");
        self.held.borrow_mut().push(Payload(payload))
    }

    /// A client that decodes every snapshot, after it fell behind: a snapshot arriving more than
    /// `gap_msec` after the last starts a poll that is held, so only its newest tick is decoded.
    /// 0: not behind, the caller applies it now. 1: held, the first of its poll (queue the flush).
    /// 2: held.
    #[func]
    pub(crate) fn hold_after_gap(&self, payload: PackedByteArray, gap_msec: i64) -> i64 {
        crate::calls::hit("GSSimSnapshotHold.hold_after_gap");
        let now = godot::classes::Time::singleton().get_ticks_msec();
        let frame = godot::classes::Engine::singleton().get_process_frames() as i64;
        let last = self.last_msec.replace(now);
        if last != 0 && now.saturating_sub(last) > gap_msec.max(0) as u64 {
            self.stall_frame.set(frame + 1);
        }
        if self.stall_frame.get() != frame + 1 {
            return 0;
        }
        if self.held.borrow_mut().push(Payload(payload)) {
            1
        } else {
            2
        }
    }

    /// The newest tick's snapshots in arrival order; nothing is held after it.
    #[func]
    fn take(&self) -> Array<PackedByteArray> {
        crate::calls::hit("GSSimSnapshotHold.take");
        let (parts, dropped) = self.held.borrow_mut().take();
        self.dropped.set(self.dropped.get() + dropped);
        parts.iter().map(|p| p.0.clone()).collect()
    }

    /// Hands the newest tick's snapshots to `link._apply_snapshot` in arrival order. After a stall (`link._behind`) the
    /// history predicted before it is dropped first (`link._drop_prediction`).
    #[func]
    fn flush(&self, mut link: Gd<Object>) {
        crate::calls::hit("GSSimSnapshotHold.flush");
        let parts = {
            let (parts, dropped) = self.held.borrow_mut().take();
            self.dropped.set(self.dropped.get() + dropped);
            parts
        };
        if parts.is_empty() || link.get("bridge").is_nil() {
            return;
        }
        link.set("snapshots_coalesced", &self.dropped.get().to_variant());
        if link.get("_behind").booleanize() {
            link.set("_behind", &false.to_variant());
            link.call("_drop_prediction", &[]);
        }
        for part in &parts {
            link.call("_apply_snapshot", &[part.0.to_variant()]);
        }
    }

    /// Snapshots of an older tick never handed back, since the start.
    #[func]
    fn dropped(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotHold.dropped");
        self.dropped.get()
    }
}

impl GSSimSnapshotHold {
    /// The newest tick's snapshots in arrival order, and how many older ones were never handed back since the start.
    pub(crate) fn newest(&self) -> (Vec<PackedByteArray>, i64) {
        let (parts, dropped) = self.held.borrow_mut().take();
        self.dropped.set(self.dropped.get() + dropped);
        (parts.into_iter().map(|p| p.0).collect(), self.dropped.get())
    }
}
