//! `GSSimReloadSequence`: one composed fc-weapons reload (`AwReloadSequence`). The script composes it and hands its
//! tables over once; a frame then asks for the hands and the bolt (`frame`) and has a view model's magazine, carried parts and bolt stood where
//! they are (`show`, `show_plain`).

use crate::gs_weapon::rig_hooks::GSSimRigHooks;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_hold::reload_seq::{Rows, Sequence};
use gs_sim_math::maxf;

use crate::names::{held, names, read};
use crate::stock::Stock;
use crate::world_hold::{gt, gv, xf};

names!(ShowNames {
    art = "_art",
    seq = "_seq",
    weapon = "_weapon",
    holder = "_holder",
    magazine = "_magazine",
    props = "_props",



    magazine_loose,
    hide_during_reload,
    prop_scale,
    own = "_own",
    own_local = "_own_local",
    own_seat = "_own_seat",
    nodes = "_nodes",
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
    #[func]
    pub(crate) fn reset_sequence(&mut self) {
        crate::calls::hit("GSSimReloadSequence.reset_sequence");
        self.sequence = Sequence::default();
    }

    /// The composed reload, in the row layouts of `gs_sim_hold::reload_seq::Rows`; false when a table is not whole.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_rows(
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
    pub(crate) fn show(&self, mut view: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimReloadSequence.show");
        KEYS.with(|k| {
            let (Some(art), Some(seq), Some(holder)) = (
                held::<Object>(&view, &k.art),
                held::<Object>(&view, &k.seq),
                held::<Node3D>(&view, &k.holder),
            ) else {
                return;
            };
            let out = self.sequence.own_magazine_out(f);
            if let Some(mut magazine) = held::<Node3D>(&view, &k.magazine) {
                magazine.set_visible(!read::<bool>(&art, &k.magazine_loose) && !out);
                magazine.set_transform(magazine_rest(&art));
            }
            let playing = f > 0.0 && f < 1.0;
            if let Some(mut parts) = held::<Node3D>(&view, &k.props) {
                self.stand_in(&mut parts, f, &holder, &seq, k);
            } else if !read::<StringName>(&art, &k.hide_during_reload).is_empty()
                && held::<Node3D>(&view, &k.weapon).is_some()
                && let Some(mut own) = own_magazine(&mut view)
            {
                own.set_visible(!out);
            }
            let (lift, back) = if playing {
                self.sequence.bolt_stroke(f)
            } else {
                (0.0, 0.0)
            };
            #[cfg(feature = "net_history")]
            crate::view_frame::set_reload_bolt(&mut view, back, lift);
            #[cfg(not(feature = "net_history"))]
            view.call("_set_bolt", &[back.to_variant(), lift.to_variant()]);
        });
    }

    /// [`Self::show`] for a view model without a bolt to draw (`ZeeViewModel`), whose gun may have a magazine node of
    /// its own (`_own_magazine`) beside the carried parts: that one, when there is one, is the seated magazine.
    #[func]
    pub(crate) fn show_plain(&self, mut view: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimReloadSequence.show_plain");
        KEYS.with(|k| {
            let (Some(art), Some(seq), Some(holder)) = (
                held::<Object>(&view, &k.art),
                held::<Object>(&view, &k.seq),
                held::<Node3D>(&view, &k.holder),
            ) else {
                return;
            };
            let out = self.sequence.own_magazine_out(f);
            let own = if crate::gs_weapon::zee::view(&view.clone().upcast(), 32) {
                crate::gs_weapon::zee::own_magazine(&view.clone().upcast(), &art)
            } else {
                own_magazine(&mut view)
            };
            if let Some(mut magazine) = held::<Node3D>(&view, &k.magazine) {
                let loose: bool = read(&art, &k.magazine_loose);
                magazine.set_visible(!loose && !out && own.is_none());
                let rest = if crate::gs_weapon::zee::view(&view.clone().upcast(), 32) {
                    crate::gs_weapon::zee::magazine_transform(&mut art.clone())
                } else {
                    magazine_rest(&art)
                };
                magazine.set_transform(rest);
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
            let node = known.or_else(|| crate::gs_weapon::prop::track(parts, i as i64));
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

static ART: Stock = Stock::new("aw_weapon_visual.gd", &["magazine_transform"]);
static VIEW: Stock = Stock::new(
    "aw_view_model.gd",
    &["_own_magazine", "_animate_magazine", "_animate_sequence"],
);
static SEQUENCE: Stock = Stock::new("aw_reload_sequence.gd", &["answer", "show_in"]);

pub(crate) fn magazine_rest(art: &Gd<Object>) -> Transform3D {
    if ART.own(art) != 0 {
        return art
            .clone()
            .call("magazine_transform", &[])
            .try_to()
            .unwrap_or_default();
    }
    use crate::weapon_fx::aim::{degrees, orientation, scaled};
    let basis =
        orientation(art.get("model_forward").to()) * degrees(art.get("magazine_rotation").to());
    Transform3D::new(
        scaled(basis, art.get("magazine_scale").to()),
        art.get("magazine_offset").to(),
    )
}

pub(crate) fn own_magazine(view: &mut Gd<Node3D>) -> Option<Gd<Node3D>> {
    if VIEW.own(view) & 1 != 0 || !VIEW.extends(view) {
        return view.call("_own_magazine", &[]).try_to().ok();
    }
    stock_own_magazine(view)
}

/// The gun's own magazine node: the carved one, else the part its art hides during a reload, else what a skin put on it.
fn stock_own_magazine(view: &Gd<Node3D>) -> Option<Gd<Node3D>> {
    let art = view.get("_art").try_to::<Gd<Object>>().ok()?;
    let own = view
        .get("_carved")
        .try_to::<Gd<Node3D>>()
        .ok()
        .or_else(|| {
            let name = art
                .get("hide_during_reload")
                .try_to_relaxed::<StringName>()
                .ok()?;
            if name.is_empty() {
                return None;
            }
            let weapon = view.get("_weapon").try_to::<Gd<Node3D>>().ok()?;
            weapon
                .find_child_ex(name.to_string().as_str())
                .owned(false)
                .done()?
                .try_cast::<Node3D>()
                .ok()
        })?;
    let row = view
        .get("_dressed")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let hidden = row
        .get("hidden")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok());
    if hidden.is_some_and(|list| list.contains(&own.to_variant())) {
        return row.get("magazine")?.try_to().ok();
    }
    Some(own)
}

pub(crate) fn sample(seq: &mut Gd<Object>, f: f64) -> [f64; 13] {
    if SEQUENCE.own(seq) & 1 == 0
        && let Ok(native) = seq.clone().try_cast::<GSSimReloadSequence>()
    {
        return native.bind().sequence.frame(f);
    }
    let row = seq
        .call("answer", &[f.to_variant()])
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    std::array::from_fn(|index| row.get(index).unwrap_or(0.0))
}

pub(crate) fn animate(view: &mut Gd<Node3D>, f: f64) {
    if VIEW.own(view) & 2 != 0 || !VIEW.extends(view) {
        view.call("_animate_magazine", &[f.to_variant()]);
        return;
    }
    if let Ok(mut seq) = view.get("_seq").try_to::<Gd<Object>>() {
        let f = f.clamp(0.0, 1.0);
        let shows = SEQUENCE.own(&seq) & 2 != 0;
        if !shows
            && !seq.get("_own_samplers").booleanize()
            && let Ok(native) = seq.clone().try_cast::<GSSimReloadSequence>()
        {
            native.bind().show(view.clone(), f);
            return;
        }
        // A sequence that draws itself, or one that is not the pack's, is asked first.
        if (shows || !SEQUENCE.extends(&seq))
            && seq
                .call("show_in", &[view.to_variant(), f.to_variant()])
                .booleanize()
        {
            return;
        }
        if VIEW.own(view) & 4 != 0 {
            view.call("_animate_sequence", &[f.to_variant()]);
        } else {
            crate::port_arena_weapons::show_through(view, &seq, f);
        }
    } else if !view.get("_magazine").is_nil()
        && let Ok(art) = view.get("_art").try_to::<Gd<Object>>()
    {
        let own = if !art.get("hide_during_reload").to::<StringName>().is_empty() {
            own_magazine(view)
        } else {
            None
        };
        crate::weapon_fx::magazine::GSSimViewMagazine::place(
            view.clone(),
            f,
            magazine_rest(&art),
            own,
        );
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    /// `AwViewModel._own_magazine`, for a class that extends it.
    #[func]
    fn own_magazine_of(view: Gd<Node3D>) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimRigHooks.own_magazine_of");
        stock_own_magazine(&view)
    }
}
