//! `GSSimReloadSequence`: one composed fc-weapons reload (`AwReloadSequence`). The script composes it and hands its
//! tables over once; a frame then asks for the hands and the bolt (`frame`) and for the carried parts (`place`).

use godot::prelude::*;
use gs_sim_hold::reload_seq::{Rows, Sequence};

use crate::world_hold::{gt, xf};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReloadSequence {
    sequence: Sequence,
}

impl GSSimReloadSequence {
    pub(crate) fn sequence(&self) -> &Sequence {
        &self.sequence
    }
}

#[godot_api]
impl GSSimReloadSequence {
    /// The composed reload, in the row layouts of `gs_sim_hold::reload_seq::Rows`; false when a table is not whole.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_rows(
        &mut self,
        head: PackedFloat64Array,
        phases: PackedFloat64Array,
        left: PackedFloat64Array,
        right: PackedFloat64Array,
        drum: PackedFloat64Array,
        props: PackedFloat64Array,
        segments: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimReloadSequence.set_rows");
        let rows = Rows {
            head: head.as_slice(),
            phases: phases.as_slice(),
            left: left.as_slice(),
            right: right.as_slice(),
            drum: drum.as_slice(),
            props: props.as_slice(),
            segments: segments.as_slice(),
        };
        match Sequence::from_rows(&rows) {
            Some(sequence) => {
                self.sequence = sequence;
                true
            }
            None => false,
        }
    }

    /// Thirteen floats at a share of the reload: `left_hand` (3), `right_offset` (3), `bolt_stroke` (2), `handle_reach`,
    /// `holds_magazine`, `own_magazine_out`, `drum_angle`, the feed cover's share.
    #[func]
    fn frame(&self, f: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimReloadSequence.frame");
        PackedFloat64Array::from(self.sequence.frame(f))
    }

    /// Every carried part at `f`: its transform in the holder's space, null out of sight. With `own_moves` the parts
    /// that are the gun's own magazine stand on `own`, the magazine's rest about its middle, at their own size.
    #[func]
    fn place(
        &self,
        f: f64,
        to_holder: Transform3D,
        size: f64,
        own_moves: bool,
        own: Transform3D,
    ) -> VarArray {
        crate::calls::hit("GSSimReloadSequence.place");
        let own = own_moves.then(|| xf(own));
        self.sequence
            .placed(f, &xf(to_holder), size, own.as_ref())
            .into_iter()
            .map(|part| part.map_or(Variant::nil(), |x| gt(x).to_variant()))
            .collect()
    }
}
