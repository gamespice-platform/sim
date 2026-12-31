//! `AwViewModel`'s frame of a reload whose sequence moves something itself, and its aim button. The pack's own reloads are
//! drawn by [`GSSimReloadSequence`] whole; here every sampler a game's sequence overrides is asked, and the rest is native.

use gs_sim_math::Vec3;
use gs_sim_hold::reload_seq::Sequence;

use crate::gs_weapon::reload_phase::AW_HOOKS;
use crate::gs_weapon::rig_hooks::GSSimRigHooks;
use crate::names::{alive, held, names, read, write};
use crate::reload_seq::{GSSimReloadSequence, magazine_rest, own_magazine};
use crate::stock::Stock;
use crate::world_hold::{gv, v3};
use godot::classes::Node3D;
use godot::prelude::*;

type Obj = Gd<Object>;

const LEFT_HAND: u32 = 1 << 11;
const RIGHT_OFFSET: u32 = 1 << 12;
const PROPS_AT: u32 = 1 << 14;
const OWN_OUT: u32 = 1 << 15;
const BOLT_BACK: u32 = 1 << 16;
const BOLT_STROKE: u32 = 1 << 18;

/// The least scale of a holder a part's size is divided by.
const LEAST_SCALE: f64 = 0.0001;

static VIEW: Stock = Stock::new("aw_view_model.gd", &["aim_input", "_toggles"]);
static RULES: Stock = Stock::new("aw_ads_rules.gd", &["toggle_for"]);

names!(Keys {
    _art,
    _seq,
    _weapon,
    _holder,
    _magazine,
    _props,
    _own,
    _own_local,
    magazine_loose,
    hide_during_reload,
    prop_scale,
    props,
    style,
    ads_rules,
    id,
    _aim_held,
    _aim_button_was,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// A sequence with the samplers its own class answers for.
struct Asked {
    script: Obj,
    own: u32,
    native: Sequence,
}

impl Asked {
    fn new(seq: &Obj) -> Self {
        let native = seq
            .clone()
            .try_cast::<GSSimReloadSequence>()
            .map(|native| native.bind().sequence().clone());
        let own = if native.is_ok() && AW_HOOKS.extends(seq) {
            AW_HOOKS.own(seq)
        } else {
            !0
        };
        Self {
            script: seq.clone(),
            own,
            native: native.unwrap_or_default(),
        }
    }

    fn ask(&self, name: &str, f: f64) -> Variant {
        self.script.clone().call(name, &[f.to_variant()])
    }

    fn point(&self, name: &str, f: f64) -> Vec3 {
        v3(self.ask(name, f).try_to().unwrap_or_default())
    }

    fn left(&self, f: f64) -> Vec3 {
        if self.own & LEFT_HAND != 0 {
            self.point("left_hand", f)
        } else {
            self.native.left_hand(f)
        }
    }

    fn right(&self, f: f64) -> Vec3 {
        if self.own & RIGHT_OFFSET != 0 {
            self.point("right_offset", f)
        } else {
            self.native.right_offset(f)
        }
    }

    fn own_out(&self, f: f64) -> bool {
        if self.own & OWN_OUT != 0 {
            self.ask("own_magazine_out", f).booleanize()
        } else {
            self.native.own_magazine_out(f)
        }
    }

    /// The bolt's (lift, back).
    fn stroke(&self, f: f64) -> (f64, f64) {
        if self.own & BOLT_STROKE != 0 {
            let told: Vector2 = self.ask("bolt_stroke", f).try_to().unwrap_or_default();
            return (f64::from(told.x), f64::from(told.y));
        }
        if self.own & BOLT_BACK != 0
            && KEYS.with(|k| self.script.get(&k.style).stringify().to_string()) != "bolt"
        {
            return (-1.0, crate::game_frame::float(&self.ask("bolt_back", f)));
        }
        self.native.bolt_stroke(f)
    }

    fn rows(&self, f: f64) -> AnyArray {
        if self.own & PROPS_AT != 0 {
            return self
                .ask("props_at", f)
                .try_to()
                .unwrap_or_else(|_| crate::any_dict::no_array());
        }
        self.stock_rows(f).upcast_any_array()
    }

    /// The stock `props_at`: a row for every track, through the hands the sequence says.
    fn stock_rows(&self, f: f64) -> VarArray {
        let placed = self
            .native
            .props_through(f, &mut |t| self.left(t), &mut |t| self.right(t));
        let tracks = KEYS.with(|k| crate::names::read_array(&self.script, &k.props));
        let mut out = VarArray::new();
        for (index, track) in tracks.iter_shared().enumerate() {
            let track = crate::any_dict::element(&track);
            let at = placed.get(index).cloned().flatten();
            let shown = at.is_some();
            let at = at.unwrap_or_default();
            let row = vdict! {
                "part" => &track.get("part").unwrap_or_default(),
                "own" => track.get("own").is_some_and(|v| v.booleanize()),
                "index" => index as i64,
                "size" => track.get("size").map_or(1.0, |v| crate::game_frame::float(&v)),
                "shown" => shown,
                "at" => gv(at.at),
                "turn" => gv(at.turn),
            };
            out.push(&row.to_variant());
        }
        out
    }
}

/// A frame of `view`'s reload `seq` at `f`: the magazine in the gun, the parts in hand and the bolt.
pub(crate) fn show_through(view: &mut Gd<Node3D>, seq: &Obj, f: f64) {
    crate::calls::hit("AwViewModel.show_through");
    KEYS.with(|k| {
        let (Some(art), Some(holder)) = (
            held::<Object>(view, &k._art),
            held::<Node3D>(view, &k._holder),
        ) else {
            return;
        };
        let asked = Asked::new(seq);
        let out = asked.own_out(f);
        if let Some(mut magazine) = alive::<Node3D>(view, &k._magazine) {
            magazine.set_visible(!read::<bool>(&art, &k.magazine_loose) && !out);
            magazine.set_transform(magazine_rest(&art));
        }
        let playing = f > 0.0 && f < 1.0;
        if let Some(parts) = alive::<Node3D>(view, &k._props) {
            stand_parts(parts, &asked, &holder, if playing { f } else { -1.0 }, k);
        } else if !read::<StringName>(&art, &k.hide_during_reload).is_empty()
            && alive::<Node3D>(view, &k._weapon).is_some()
            && let Some(mut own) = own_magazine(view)
        {
            own.set_visible(!out);
        }
        let (lift, back) = if playing {
            asked.stroke(f)
        } else {
            (0.0, 0.0)
        };
        #[cfg(feature = "net_history")]
        crate::view_frame::set_reload_bolt(view, back, lift);
        #[cfg(not(feature = "net_history"))]
        view.call("_set_bolt", &[back.to_variant(), lift.to_variant()]);
    });
}

fn stand_parts(parts: Gd<Node3D>, asked: &Asked, holder: &Gd<Node3D>, f: f64, k: &Keys) {
    let to_holder = holder.get_transform();
    let scale = f64::from(to_holder.basis.get_scale().x).max(LEAST_SCALE);
    let size = crate::game_frame::float(&asked.script.get(&k.prop_scale)) / scale;
    let mut props = parts.upcast::<Object>();
    let moving = crate::shot_frame::stand_rows(
        &mut props,
        asked.rows(f),
        to_holder.affine_inverse(),
        size,
    );
    if !moving && let Some(mut own) = alive::<Node3D>(&props, &k._own) {
        // In its well until the hand pulls it, out of sight while the hand fetches the next, in its well again.
        own.set_transform(read(&props, &k._own_local));
        own.set_visible(!asked.own_out(f));
    }
}

/// Whether the aim button toggles for the weapon in hand.
fn toggles(view: &Obj, k: &Keys) -> bool {
    if VIEW.own(view) & 2 != 0 {
        return view.clone().call("_toggles", &[]).booleanize();
    }
    let (Some(mut rules), Some(art)) = (
        held::<Object>(view, &k.ads_rules),
        held::<Object>(view, &k._art),
    ) else {
        return false;
    };
    let id = read::<StringName>(&art, &k.id);
    if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
        return rules.call("toggle_for", &[id.to_variant()]).booleanize();
    }
    crate::gs_weapon::ads::rule(&rules, &id, "toggle").booleanize()
}

fn stock_input(view: &mut Obj, pressed: bool) {
    KEYS.with(|k| {
        if !toggles(view, k) {
            write(view, &k._aim_held, pressed);
        } else if pressed && !read::<bool>(view, &k._aim_button_was) {
            let held = !read::<bool>(view, &k._aim_held);
            write(view, &k._aim_held, held);
        }
        write(view, &k._aim_button_was, pressed);
    });
}

/// The aim button of an `AwViewModel` whose class keeps the stock `aim_input`; false for any other view.
pub(crate) fn aim_input(view: &mut Obj, pressed: bool) -> bool {
    let stock = VIEW.extends(view) && VIEW.own(view) & 1 == 0;
    if stock {
        stock_input(view, pressed);
    }
    stock
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    /// `AwReloadSequence.props_at`: every track at a share of the reload, `{part, own, index, size, shown, at, turn}`.
    #[func]
    fn reload_props_at(seq: Obj, f: f64) -> VarArray {
        Asked::new(&seq).stock_rows(f)
    }

    /// `AwViewModel.aim_input`.
    #[func]
    fn aw_aim_input(mut view: Obj, pressed: bool) {
        stock_input(&mut view, pressed);
    }
}
