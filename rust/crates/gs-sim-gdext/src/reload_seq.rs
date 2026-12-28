//! `GSSimReloadSequence`: one composed fc-weapons reload (`AwReloadSequence`). The script composes it and hands its
//! tables over once; a frame then asks for the hands and the bolt (`frame`) and has a view model's magazine, carried parts and bolt stood where
//! they are (`show`, `show_plain`).

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_hold::reload_seq::{Rows, Sequence};
use gs_sim_math::maxf;

use crate::names::{held, names, read};
use crate::world_hold::{gt, gv, xf};

names!(ShowNames {
    art = "_art",
    seq = "_seq",
    weapon = "_weapon",
    holder = "_holder",
    magazine = "_magazine",
    props = "_props",
    own_magazine = "_own_magazine",
    set_bolt = "_set_bolt",
    magazine_transform,
    magazine_loose,
    hide_during_reload,
    prop_scale,
    own = "_own",
    own_local = "_own_local",
    own_seat = "_own_seat",
    nodes = "_nodes",
    build = "_build",
});

thread_local! {
    static KEYS: ShowNames = ShowNames::default();
}

/// The least scale of a holder a part's size is divided by.
const LEAST_SCALE: f64 = 0.0001;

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

    /// A first-person reload's frame at `f`: the magazine in the gun, the parts in hand (`_props`, aw_reload_props.gd)
    /// and the bolt, through the view model's `_set_bolt`.
    #[func]
    fn show(&self, mut view: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimReloadSequence.show");
        KEYS.with(|k| {
            let (Some(mut art), Some(seq), Some(holder)) = (
                held::<Object>(&view, &k.art),
                held::<Object>(&view, &k.seq),
                held::<Node3D>(&view, &k.holder),
            ) else {
                return;
            };
            let out = self.sequence.own_magazine_out(f);
            if let Some(mut magazine) = held::<Node3D>(&view, &k.magazine) {
                magazine.set_visible(!read::<bool>(&art, &k.magazine_loose) && !out);
                if let Ok(rest) = art.call(&k.magazine_transform, &[]).try_to::<Transform3D>() {
                    magazine.set_transform(rest);
                }
            }
            let playing = f > 0.0 && f < 1.0;
            if let Some(mut parts) = held::<Node3D>(&view, &k.props) {
                self.stand_in(&mut parts, f, &holder, &seq, k);
            } else if !read::<StringName>(&art, &k.hide_during_reload).is_empty()
                && held::<Node3D>(&view, &k.weapon).is_some()
                && let Ok(Some(mut own)) = view
                    .call(&k.own_magazine, &[])
                    .try_to::<Option<Gd<Node3D>>>()
            {
                own.set_visible(!out);
            }
            let (lift, back) = if playing {
                self.sequence.bolt_stroke(f)
            } else {
                (0.0, 0.0)
            };
            view.call(&k.set_bolt, &[back.to_variant(), lift.to_variant()]);
        });
    }

    /// [`Self::show`] for a view model without a bolt to draw (`ZeeViewModel`), whose gun may have a magazine node of
    /// its own (`_own_magazine`) beside the carried parts: that one, when there is one, is the seated magazine.
    #[func]
    fn show_plain(&self, mut view: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimReloadSequence.show_plain");
        KEYS.with(|k| {
            let (Some(mut art), Some(seq), Some(holder)) = (
                held::<Object>(&view, &k.art),
                held::<Object>(&view, &k.seq),
                held::<Node3D>(&view, &k.holder),
            ) else {
                return;
            };
            let out = self.sequence.own_magazine_out(f);
            let own = view
                .call(&k.own_magazine, &[])
                .try_to::<Option<Gd<Node3D>>>()
                .ok()
                .flatten();
            if let Some(mut magazine) = held::<Node3D>(&view, &k.magazine) {
                let loose: bool = read(&art, &k.magazine_loose);
                magazine.set_visible(!loose && !out && own.is_none());
                if let Ok(rest) = art.call(&k.magazine_transform, &[]).try_to::<Transform3D>() {
                    magazine.set_transform(rest);
                }
            }
            if let Some(mut own) = own {
                own.set_visible(!out);
            }
            if let Some(mut parts) = held::<Node3D>(&view, &k.props) {
                self.stand_in(&mut parts, f, &holder, &seq, k);
            }
        });
    }
}

impl GSSimReloadSequence {
    /// The support hand and the firing hand's offset from its grip at `f`, in the aim node's space.
    pub(crate) fn hands(&self, f: f64) -> (Vector3, Vector3) {
        (
            gv(self.sequence.left_hand(f)),
            gv(self.sequence.right_offset(f)),
        )
    }

    /// Stands the carried parts of `seq` under a view model's `holder` at `f`, none outside the reload.
    fn stand_in(
        &self,
        parts: &mut Gd<Node3D>,
        f: f64,
        holder: &Gd<Node3D>,
        seq: &Gd<Object>,
        k: &ShowNames,
    ) {
        let to_holder = holder.get_transform();
        let scale = maxf(f64::from(to_holder.basis.get_scale().x), LEAST_SCALE);
        self.stand(
            parts,
            if f > 0.0 && f < 1.0 { f } else { -1.0 },
            to_holder.affine_inverse(),
            read::<f64>(seq, &k.prop_scale) / scale,
            k,
        );
    }

    /// Stands every carried part at `f`. A part is built by the script's `_build` when it is first in sight; the gun's
    /// own magazine is in its well until the hand pulls it and out of sight while the hand fetches the next.
    fn stand(
        &self,
        parts: &mut Gd<Node3D>,
        f: f64,
        to_holder: Transform3D,
        size: f64,
        k: &ShowNames,
    ) {
        let mut own = held::<Node3D>(parts, &k.own);
        let seat = own.is_some().then(|| xf(read(parts, &k.own_seat)));
        let nodes: VarDictionary = read(parts, &k.nodes);
        let mut own_moving = false;
        let placed = self.sequence.placed(f, &xf(to_holder), size, seat.as_ref());
        for (i, at) in placed.into_iter().enumerate() {
            let at = at.map(gt);
            if let Some(own) = own.as_mut().filter(|_| self.sequence.is_own(i)) {
                if let Some(at) = at.filter(|at| at.origin.is_finite()) {
                    own.set_global_transform(parts.get_global_transform() * at);
                    own.set_visible(true);
                    own_moving = true;
                }
                continue;
            }
            let known = nodes
                .get(i as i64)
                .and_then(|node| node.try_to::<Gd<Node3D>>().ok());
            let Some(at) = at else {
                if let Some(mut gone) = known {
                    gone.set_visible(false);
                }
                continue;
            };
            let node = known.or_else(|| {
                parts
                    .call(&k.build, &[(i as i64).to_variant()])
                    .try_to::<Option<Gd<Node3D>>>()
                    .ok()
                    .flatten()
            });
            if let Some(mut node) = node {
                node.set_transform(at);
                node.set_visible(at.origin.is_finite());
            }
        }
        if let Some(mut own) = own.filter(|_| !own_moving) {
            own.set_transform(read(parts, &k.own_local));
            own.set_visible(!self.sequence.own_magazine_out(f));
        }
    }
}
