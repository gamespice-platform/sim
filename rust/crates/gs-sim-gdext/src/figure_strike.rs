//! `GSSimFigureStrike`: one figure's blow or throw posed over its clip (`gs_sim_figure::melee`).
//!
//! The script begins a stroke and asks for one pose a drawn frame while it lasts; the time, the keys
//! and the bones are here. Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::melee::{self, Bones};
use gs_sim_math::{Quat, Xform};

use crate::figure::{Skel, parents_of, xf};
use crate::stock::Stock;
use godot::classes::{AnimationPlayer, Object};
type Figure = Gd<Object>;
static FIGURE: Stock = Stock::new("gs_humanoid_figure.gd", &["swing", "throw_release", "bash"]);
static OVERLAY: Stock = Stock::new("gs_humanoid_figure_overlays.gd", &["_begin_strike"]);
static CLIPS: Stock = Stock::new("gs_humanoid_figure_clips.gd", &["_start_overlay"]);
static ARM: Stock = Stock::new("gs_humanoid_arm_pose.gd", &["release", "_cock_share"]);
fn overlay(figure: &mut Figure, which: &StringName, rate: f64) {
    if CLIPS.own(figure) != 0 {
        figure.call("_start_overlay", vslice![*which, rate]);
        return;
    }
    let Ok(anim) = figure.get("_anim").try_to::<Gd<AnimationPlayer>>() else {
        return;
    };
    if !anim.has_animation(which) {
        return;
    }
    figure.set("_overlay_loop", &false.to_variant());
    figure.set("_overlay_stopping", &false.to_variant());
    figure.set("_stop_time", &0.0f64.to_variant());
    figure.set("_overlay_blend", &0.08f64.to_variant());
    figure.set("action", &StringName::default().to_variant());
    figure.set("overlay", &which.to_variant());
    figure.set("_overlay_time", &0.0f64.to_variant());
    figure.set("_overlay_rate", &rate.to_variant());
    figure.set("_overlay_gain", &1.0f64.to_variant());
}
fn start(figure: &mut Figure, which: &str, entry: f64, stock: bool) {
    if !stock && OVERLAY.own(figure) != 0 {
        figure.call("_begin_strike", vslice![which, entry]);
        return;
    }
    let gun = which == "BASH";
    if !figure.get("native_strikes").booleanize()
        || (figure.get("hold").to::<i64>() == 1) != gun
        || figure.get("downed").booleanize()
    {
        return;
    }
    let kind = match which {
        "SLASH" => melee::SLASH,
        "STAB" => melee::STAB,
        "PUNCH" => melee::PUNCH,
        "KNIFE_THROW" => melee::KNIFE_THROW,
        "GRENADE_THROW" => melee::GRENADE_THROW,
        "BASH" => melee::BASH,
        _ => return,
    };
    let mut native = if let Ok(held) = figure.get("_strike_n").try_to::<Gd<GSSimFigureStrike>>() {
        held
    } else {
        let mut native = GSSimFigureStrike::new_gd();
        native.bind_mut().body = figure.get("strike_body").to();
        figure.set("_strike_n", &native.to_variant());
        native
    };
    native.bind_mut().begin(kind, entry);
    figure.set("_struck", &true.to_variant());
    figure.set("_struck_gun", &gun.to_variant());
    if let Ok(mut arms) = figure.get("arms").try_to::<Figure>() {
        arms.set("struck", &(!gun).to_variant());
    }
}
pub(crate) fn flinch(figure: &mut Figure) {
    static HIT: Stock = Stock::new("gs_humanoid_figure.gd", &["flinch"]);
    if !HIT.extends(figure) || HIT.own(figure) != 0 {
        figure.call("flinch", &[]);
        return;
    }
    flinch_stock(figure);
}

fn flinch_stock(figure: &mut Figure) {
    let gain = figure.get("flinch_gain").to::<f64>();
    let blend = figure.get("flinch_blend_in").to::<f64>();
    let hit = StringName::from("hit");
    let incoming = figure.get("overlay").to::<StringName>() == hit
        && figure.get("_overlay_time").to::<f64>() < 2.0 * blend;
    if gain > 0.0 && !incoming {
        overlay(figure, &hit, 1.0);
        figure.set("_overlay_gain", &gain.to_variant());
        figure.set("_overlay_blend", &blend.to_variant());
    }
    if let Ok(mut secondary) = figure.get("secondary").try_to::<Figure>() {
        crate::secondary::hit(&mut secondary, 1.0);
    }
}

#[cfg(feature = "motor")]
pub(crate) fn flinch_seen(player: &mut Figure) {
    static BODY: Stock = Stock::new("fc_player_build.gd", &["flinch_seen"]);
    if !BODY.extends(player) || BODY.own(player) != 0 {
        player.call("flinch_seen", &[]);
        return;
    }
    if !player.get("_told_of_damage").booleanize()
        && crate::fc_tick::who::living(player)
        && let Ok(mut figure) = player.get("figure").try_to::<Figure>()
    {
        flinch(&mut figure);
    }
}

pub(crate) fn swing(figure: &mut Figure, mut which: StringName) {
    if which.is_empty() {
        which = if figure.get("hold").to::<i64>() == 0 {
            "punch".into()
        } else {
            "slash".into()
        };
    }
    overlay(figure, &which, 1.4);
    start(figure, &which.to_string().to_uppercase(), 0.0, false);
}
fn release(figure: &mut Figure) {
    let Ok(mut arms) = figure.get("arms").try_to::<Figure>() else {
        return;
    };
    arms.set("charge", &(-1.0f64).to_variant());
    if !ARM.extends(&arms) || ARM.own(&arms) != 0 {
        arms.call("release", &[]);
    } else {
        let f = arms.get("cocked").to::<f64>().clamp(0.0, 1.0);
        let entry = arms.get("wind").to::<f64>() * (0.25 + 0.75 * f * f * (3.0 - 2.0 * f));
        arms.set("release_from", &entry.to_variant());
        for key in ["release_at", "wind", "_hold_left"] {
            arms.set(key, &0.0f64.to_variant());
        }
    }
    let name = if figure.get("throws_blade").booleanize() {
        "KNIFE_THROW"
    } else {
        "GRENADE_THROW"
    };
    start(figure, name, arms.get("release_from").to(), false);
}
pub(crate) fn throw_in_hand(figure: &mut Figure, lob: bool) {
    let custom = if FIGURE.extends(figure) {
        FIGURE.own(figure)
    } else {
        u32::MAX
    };
    if lob && figure.has_method("throw_release") {
        if custom & 2 != 0 {
            figure.call("throw_release", &[]);
        } else {
            release(figure);
        }
    } else if custom & 1 != 0 {
        figure.call("swing", vslice![StringName::from("slash")]);
    } else {
        swing(figure, "slash".into());
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureStrike {
    kind: i64,
    /// Seconds into the stroke, at or past its length when none plays.
    time: f64,
    length: f64,
    entry: f64,
    /// The pose a stroke begun inside another starts at.
    from: Option<melee::Key>,
    armed: i64,
    bones: Option<Bones>,
    stance: melee::Stance,
    /// How much of the hips', legs' and head's part is drawn (0: arms and chest only).
    #[var]
    #[init(val = 1.0)]
    body: f64,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
}

#[godot_api]
impl GSSimFigureStrike {
    #[func]
    fn flinch_figure(mut figure: Figure) {
        crate::calls::hit("GSSimFigureStrike.flinch_figure");
        flinch_stock(&mut figure);
    }
    #[func]
    fn swing_figure(mut figure: Figure, which: StringName) {
        crate::calls::hit("GSSimFigureStrike.swing_figure");
        swing(&mut figure, which)
    }
    #[func]
    fn release_figure(mut figure: Figure) {
        crate::calls::hit("GSSimFigureStrike.release_figure");
        release(&mut figure)
    }
    #[func]
    fn begin_figure(mut figure: Figure, which: GString, entry: f64) {
        crate::calls::hit("GSSimFigureStrike.begin_figure");
        let _entered = crate::stock::entered(&figure, "_begin_strike");
        start(&mut figure, &which.to_string(), entry, true)
    }
    #[constant]
    const API: i64 = 1;
    #[constant]
    const SLASH: i64 = melee::SLASH;
    #[constant]
    const STAB: i64 = melee::STAB;
    #[constant]
    const PUNCH: i64 = melee::PUNCH;
    #[constant]
    const KNIFE_THROW: i64 = melee::KNIFE_THROW;
    #[constant]
    const GRENADE_THROW: i64 = melee::GRENADE_THROW;
    #[constant]
    const BASH: i64 = melee::BASH;

    /// Starts a stroke of [param kind]. [param entry] is how much of its first pose is drawn already
    /// (a throw's wind-up, 0 to 1). The same kind told again as it starts is one stroke: a throw is
    /// heard of twice, by its use and by its wind-up ending.
    #[func]
    fn begin(&mut self, kind: i64, entry: f64) {
        crate::calls::hit("GSSimFigureStrike.begin");
        if kind == self.kind && self.time < self.length.min(0.2) {
            return;
        }
        // A stroke begun inside another goes on from what is drawn now.
        let drawn = (self.time < self.length)
            .then(|| melee::sample(self.kind, self.time / self.length, self.entry, self.from))
            .flatten();
        self.from = drawn.map(|d| d.0);
        self.kind = kind;
        self.entry = drawn.map_or(entry, |d| d.1);
        self.time = 0.0;
        self.length = melee::seconds(kind);
    }

    /// Ends the stroke: the figure died, or took a gun.
    #[func]
    pub(crate) fn stop(&mut self) {
        crate::calls::hit("GSSimFigureStrike.stop");
        self.length = 0.0;
    }

    /// Steps the stroke by [param delta] seconds and writes it over the pose. [param to_figure] is
    /// skeleton space to the figure's frame. False once it has ended.
    #[func]
    pub(crate) fn pose(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_figure: Transform3D,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimFigureStrike.pose");
        if delta.is_finite() && delta > 0.0 {
            self.time += delta;
        }
        let Some(mut skeleton) = skeleton else {
            return self.time < self.length;
        };
        let t = if self.length > 0.0 {
            self.time / self.length
        } else {
            1.0
        };
        let Some((key, weight)) = melee::sample(self.kind, t, self.entry, self.from) else {
            return false;
        };
        let id = skeleton.instance_id().to_i64();
        if id != self.armed || self.parents.len() != skeleton.get_bone_count() as usize {
            self.armed = id;
            self.parents = parents_of(&skeleton);
            let find = |name: &str| skeleton.find_bone(name);
            let leg =
                |side: &str| ["UpperLeg", "LowerLeg", "Foot"].map(|n| find(&format!("{n}.{side}")));
            let legs = [leg("L"), leg("R")];
            // The bone both legs and the trunk hang from: `Body` in the kit's rig, else the hips.
            let mut pelvis = find("Body");
            if pelvis < 0 {
                pelvis = find("Hips");
            }
            let under = |mut at: i32| {
                while at >= 0 && at != pelvis {
                    at = self.parents.get(at as usize).copied().unwrap_or(-1);
                }
                at >= 0
            };
            let chest = find("Torso");
            if !(under(legs[0][0]) && under(legs[1][0]) && under(chest)) {
                pelvis = -1;
            }
            self.stance = melee::Stance::default();
            self.bones = Some(Bones {
                chest,
                head: find("Head"),
                pelvis,
                legs,
                right: [find("UpperArm.R"), find("LowerArm.R"), find("Middle1.R")],
                left: [find("UpperArm.L"), find("LowerArm.L"), find("Middle1.L")],
            });
        }
        let Some(bones) = self.bones else {
            return false;
        };
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        melee::apply(
            &mut pose,
            &bones,
            &xf(&to_figure),
            &key,
            weight,
            self.body,
            self.kind != melee::BASH,
            &mut self.stance,
        );
        true
    }
}
