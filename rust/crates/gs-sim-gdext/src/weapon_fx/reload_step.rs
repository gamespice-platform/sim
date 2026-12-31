//! `GSSimViewReloadStep`: one step of a first-person reload or switch: how far it is between two simulation ticks, the
//! loaded round and the spent tubes, the held bolt running home, the feed cover, the drum and the handling sounds due.
//!
//! The view model keeps the state. Its `_animate_magazine`, `_end_sequence`, `_lift_cover` and `_seat_cover` stay hooks: the
//! first is asked once a step, the others only when a reload ends or the cover leaves or meets its seat.

use godot::classes::{Engine, MeshInstance3D, Node3D, Object};
use godot::prelude::*;
use gs_sim_math::clampf;

use super::aim::{degrees, smoothstep};
use crate::any_dict::{array, element};
use crate::names::{alive, names, read, write};

names!(StepNames {
    art = "_art",
    seq = "_seq",
    pose = "_pose",
    weapon = "_weapon",
    drum = "_drum",
    drum_rest = "_drum_rest",
    rounds_in = "_rounds_in",
    seq_ran = "_seq_ran",
    bolt_hold = "_bolt_hold",
    fraction = "_reload_fraction",
    reload_base = "_reload_base",
    reload_per_tick = "_reload_per_tick",
    deploy_base = "_deploy_base",
    deploy_per_tick = "_deploy_per_tick",
    cue_plan = "_cue_plan",
    cue_next = "_cue_next",
    lift_cover = "_lift_cover",
    seat_cover = "_seat_cover",
    reload_cue,
    reload,
    held_open,
    phases,
    loaded_from = "_loaded_from",
    pose_reload = "_reload",
    pose_deploy = "_deploy",
    holstering = "_holstering",
    optic_rest = "aw_optic_rest",
});

thread_local! {
    static KEYS: StepNames = StepNames::default();
}

/// The share of the reload the held bolt takes to run home once the fresh magazine is seated.
const CLOSE_SHARE: f64 = 0.03;
/// The least a held bolt is drawn back while its reload plays: at 0 the hold is over.
const HELD: f64 = 0.0001;
/// Where the drum's turn and the feed cover's opening are in a composed reload's answer.
const DRUM: usize = 11;
const COVER: usize = 12;

/// `base` moved on by `into` of a tick of `per_tick`, kept off the end it moves toward so only the simulation gets there.
fn sub_tick(base: f64, per_tick: f64, into: f64) -> f64 {
    let next = base + per_tick * clampf(into, 0.0, 1.0);
    if per_tick > 0.0 {
        next.min(base.max(0.9999))
    } else {
        next.max(base.min(0.0001))
    }
}

/// Whether a reload is on its way at `f`.
fn under_way(f: f64) -> bool {
    f > 0.0 && f < 1.0
}

/// A number of a table row, written whole or not.
fn number(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or(0.0)
}

/// The numbers of a row's list, 0 for the ones it leaves out.
fn numbers<const N: usize>(v: Option<Variant>) -> [f64; N] {
    let list = v
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .map(array)
        .unwrap_or_default();
    std::array::from_fn(|i| list.get(i).map_or(0.0, |n| number(&n)))
}

/// A turn about a line through `pivot`.
fn about(turn: Basis, pivot: Vector3) -> Transform3D {
    Transform3D::new(turn, pivot - turn * pivot)
}

/// The loaded round shows while the gun holds one, in a reload from the moment the hand has seated it; the open mouths of a
/// cluster's spent tubes show from the last to the first, and not while a reload draws its own.
fn show_rounds(view: &Gd<Node3D>, k: &StepNames) {
    let Some(weapon) = alive::<Node3D>(view, &k.weapon) else {
        return;
    };
    let rounds = read::<i64>(view, &k.rounds_in);
    let f = read::<f64>(view, &k.fraction);
    let seq = alive::<Object>(view, &k.seq);
    let playing = seq.is_some() && under_way(f);
    if let Some(mut bores) = weapon.try_get_node_as::<Node3D>("EmptyBores") {
        bores.set_visible(rounds >= 0 && !playing);
        for i in 0..bores.get_child_count() {
            if let Some(mut bore) = bores.get_child(i).and_then(|b| b.try_cast::<Node3D>().ok()) {
                bore.set_visible(i64::from(i) >= rounds);
            }
        }
    }
    if let Some(mut round) = weapon.try_get_node_as::<Node3D>("LoadedRound") {
        round.set_visible(match seq {
            Some(seq) if playing => f >= read::<f64>(&seq, &k.loaded_from),
            _ => rounds != 0,
        });
    }
}

/// When the fresh magazine is in: the start of the bolt's release, else the end of the seat, -1 without either.
fn seated_at(seq: &Gd<Object>, k: &StepNames) -> f64 {
    let phases = seq
        .get(&k.phases)
        .try_to::<AnyArray>()
        .map(array)
        .unwrap_or_default();
    let span = |name: &str| {
        phases
            .iter_shared()
            .map(|p| element(&p))
            .find(|p| p.get("name").is_some_and(|n| n.stringify() == name))
            .map(|p| ["t0", "t1"].map(|end| p.get(end).map_or(0.0, |t| number(&t))))
            .unwrap_or([-1.0, -1.0])
    };
    let release = span("release")[0];
    if release >= 0.0 {
        release
    } else {
        span("seat")[1]
    }
}

/// The held bolt of a gun reloaded from empty runs home once the magazine is seated.
fn close_bolt(view: &mut Gd<Node3D>, f: f64, k: &StepNames) {
    if f <= 0.0 || read::<f64>(view, &k.bolt_hold) <= 0.0 {
        return;
    }
    let Some(seq) = alive::<Object>(view, &k.seq) else {
        return;
    };
    if read::<bool>(&seq, &k.held_open) {
        let seated = seq
            .get("_seated_at")
            .try_to_relaxed::<f64>()
            .unwrap_or_else(|_| seated_at(&seq, k));
        let hold = (1.0 - smoothstep(seated, seated + CLOSE_SHARE, f)).max(HELD);
        write(view, &k.bolt_hold, hold);
    }
}

/// Where the parts between `weapon` and `made` put it, in the gun's space.
fn body_of(weapon: &Gd<Node3D>, made: &Gd<Node>) -> Transform3D {
    let top = weapon.clone().upcast::<Node>();
    let mut body = Transform3D::IDENTITY;
    let mut up = made.get_parent();
    while let Some(node) = up.filter(|node| *node != top) {
        up = node.get_parent();
        if let Ok(part) = node.try_cast::<Node3D>() {
            body = part.get_transform() * body;
        }
    }
    body
}

/// The feed cover `share` open about its hinge, the optic bolted to it carried along.
fn swing_cover(view: &mut Gd<Node3D>, row: &VarDictionary, share: f64, k: &StepNames) {
    let Some(weapon) = alive::<Node3D>(view, &k.weapon) else {
        return;
    };
    static COVER: crate::stock::Stock =
        crate::stock::Stock::new("aw_view_model_reload.gd", &["_lift_cover", "_seat_cover"]);
    let hooks = if COVER.extends(view) {
        COVER.own(view)
    } else {
        u32::MAX
    };
    let part = |name: &str| weapon.find_child_ex(name).owned(false).done();
    let mut cover = part("feed_cover").and_then(|n| n.try_cast::<MeshInstance3D>().ok());
    let open = cover.as_ref().is_some_and(|made| made.is_visible());
    if share <= 0.0 {
        if open {
            if hooks & 2 != 0 {
                view.call(&k.seat_cover, &[]);
            } else {
                crate::feed_cover::GSSimFeedCover::seat(Some(weapon.clone()));
            }
        }
        return;
    }
    if !open {
        if hooks & 1 != 0 {
            view.call(&k.lift_cover, &[]);
        } else {
            crate::feed_cover::GSSimFeedCover::lift(Some(weapon.clone()), row.clone());
        }
        cover = part("feed_cover").and_then(|n| n.try_cast::<MeshInstance3D>().ok());
    }
    let Some(mut made) = cover else {
        return;
    };
    let [x, y, z] = numbers::<3>(row.get("hinge"));
    let opening = row.get("open").map_or(0.0, |v| number(&v)) * share.min(1.0);
    let at = about(
        degrees(Vector3::new(-opening as f32, 0.0, 0.0)),
        Vector3::new(x as f32, y as f32, z as f32),
    );
    made.set_transform(at);
    let Some(mut optic) = part("socket_optic").and_then(|n| n.try_cast::<Node3D>().ok()) else {
        return;
    };
    if let Ok(rest) = optic
        .get_meta_ex(&k.optic_rest)
        .default(&Variant::nil())
        .done()
        .try_to::<Transform3D>()
    {
        let body = body_of(&weapon, &made.clone().upcast());
        optic.set_transform(body * at * body.affine_inverse() * rest);
    }
}

/// `node`, at rest `rest` in the gun, turned as the row says: about `axis` [x, y] along the bore, or for barrels that break
/// open about `hinge` [y, z] across the gun, muzzle up.
pub(super) fn turn(node: &mut Gd<Node3D>, rest: Transform3D, row: &VarDictionary, by: f64) {
    let hinge = row.get("hinge");
    let at = if hinge.is_some() {
        let [y, z] = numbers::<2>(hinge);
        about(
            degrees(Vector3::new(by as f32, 0.0, 0.0)),
            Vector3::new(0.0, y as f32, z as f32),
        )
    } else {
        let [x, y] = numbers::<2>(row.get("axis"));
        about(
            degrees(Vector3::new(0.0, 0.0, by as f32)),
            Vector3::new(x as f32, y as f32, 0.0),
        )
    };
    node.set_transform(at * rest);
}

/// The cover and the drum as the composed reload has them at `f`.
fn move_parts(view: &mut Gd<Node3D>, f: f64, k: &StepNames) {
    let (Some(mut seq), Some(art)) = (alive::<Object>(view, &k.seq), alive::<Object>(view, &k.art))
    else {
        return;
    };
    let row = element(&art.get(&k.reload));
    let cover = row.get("cover");
    let drum = alive::<Node3D>(view, &k.drum);
    if cover.is_none() && drum.is_none() {
        return;
    }
    let answer = crate::reload_seq::sample(&mut seq, f);
    let at = |i: usize| answer[i];
    if let Some(cover) = cover {
        swing_cover(view, &element(&cover), at(COVER), k);
    }
    if let (Some(mut drum), Some(spec)) = (drum, row.get("drum")) {
        turn(
            &mut drum,
            read(view, &k.drum_rest),
            &element(&spec),
            at(DRUM),
        );
    }
}

/// Every handling sound whose moment has come, each once.
fn sound_cues(view: &mut Gd<Node3D>, f: f64, k: &StepNames) {
    if f <= 0.0 {
        return;
    }
    let Ok(plan) = view.get(&k.cue_plan).try_to::<AnyArray>().map(array) else {
        return;
    };
    let from = read::<i64>(view, &k.cue_next).max(0) as usize;
    let due: Vec<VarDictionary> = (from..plan.len())
        .filter_map(|i| plan.get(i))
        .map(|cue| element(&cue))
        .take_while(|cue| cue.get("t").map_or(0.0, |t| number(&t)) <= f)
        .collect();
    if due.is_empty() {
        return;
    }
    write(view, &k.cue_next, (from + due.len()) as i64);
    for cue in due {
        let name = cue.get("cue").unwrap_or_default();
        let db = cue.get("db").map_or(0.0, |v| number(&v));
        view.emit_signal(&k.reload_cue, &[name, db.to_variant()]);
    }
}

fn step(view: &mut Gd<Node3D>, f: f64, k: &StepNames) {
    close_bolt(view, f, k);
    write(view, &k.fraction, f);
    show_rounds(view, k);
    if alive::<Object>(view, &k.seq).is_some() {
        if f > 0.0 {
            write(view, &k.seq_ran, true);
        } else if read::<bool>(view, &k.seq_ran) {
            crate::gs_weapon::reload::end(&mut view.clone().upcast());
        }
    }
    if let Some(mut pose) = alive::<Object>(view, &k.pose) {
        write(&mut pose, &k.pose_reload, clampf(f, 0.0, 1.0));
    }
    crate::reload_seq::animate(view, f);
    move_parts(view, f, k);
    sound_cues(view, f, k);
}

/// The pose's switch at `fraction`; a gun on its way down from the hand is being holstered.
fn deploy(pose: &mut Gd<Object>, fraction: f64, k: &StepNames) {
    if !fraction.is_finite() {
        return;
    }
    let next = clampf(fraction, 0.0, 1.0);
    let was = read::<f64>(pose, &k.pose_deploy);
    if next < was && was >= 1.0 {
        write(pose, &k.holstering, true);
    } else if next > was && was <= 0.0 {
        write(pose, &k.holstering, false);
    }
    write(pose, &k.pose_deploy, next);
    if next < 1.0 {
        let inspect = pose.get("_inspect").to::<f64>();
        if inspect < 1.0 {
            pose.set("_inspect", &inspect.max(0.0).to_variant());
            let weight = pose.get("_inspect_weight").to::<f64>().min(0.999);
            pose.set("_inspect_weight", &weight.to_variant());
        }
    }
}

pub(crate) fn set_deploy(pose: &mut Gd<Object>, fraction: f64) {
    KEYS.with(|k| deploy(pose, fraction, k));
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewReloadStep {}

#[godot_api]
impl GSSimViewReloadStep {
    /// The view's reload at the share `f` the simulation set.
    #[func]
    pub(crate) fn step(mut view: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimViewReloadStep.step");
        KEYS.with(|k| step(&mut view, f, k));
    }

    /// Once a frame: the reload and the switch moved on by the part of a tick that has run since the simulation set them.
    #[func]
    pub(crate) fn smooth(mut view: Gd<Node3D>) {
        crate::calls::hit("GSSimViewReloadStep.smooth");
        let into = Engine::singleton().get_physics_interpolation_fraction();
        KEYS.with(|k| {
            let per_tick = read::<f64>(&view, &k.reload_per_tick);
            let base = read::<f64>(&view, &k.reload_base);
            if per_tick > 0.0 && under_way(base) {
                step(&mut view, sub_tick(base, per_tick, into), k);
            }
            let per_tick = read::<f64>(&view, &k.deploy_per_tick);
            if per_tick != 0.0
                && let Some(mut pose) = alive::<Object>(&view, &k.pose)
            {
                let base = read::<f64>(&view, &k.deploy_base);
                deploy(&mut pose, sub_tick(base, per_tick, into), k);
            }
        });
    }

    /// Shows the loaded round and the spent tubes for the rounds in the gun.
    #[func]
    pub(crate) fn rounds(view: Gd<Node3D>) {
        crate::calls::hit("GSSimViewReloadStep.rounds");
        KEYS.with(|k| show_rounds(&view, k));
    }

    /// Turns a gun's drum, or the barrels that break open, `by` degrees from `rest` as its `row` says.
    #[func]
    fn turn_drum(mut node: Gd<Node3D>, rest: Transform3D, row: AnyDictionary, by: f64) {
        crate::calls::hit("GSSimViewReloadStep.turn_drum");
        turn(&mut node, rest, &crate::any_dict::read(row), by);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_between_ticks_never_reaches_the_end() {
        assert_eq!(sub_tick(0.5, 0.1, 0.5), 0.55);
        assert_eq!(sub_tick(0.95, 0.1, 1.0), 0.9999);
        assert_eq!(sub_tick(0.05, -0.1, 1.0), 0.0001);
        assert_eq!(sub_tick(0.5, 0.1, 4.0), 0.6);
    }

    #[test]
    fn a_reload_is_under_way_between_its_ends() {
        assert!(under_way(0.5));
        assert!(!under_way(0.0));
        assert!(!under_way(1.0));
    }
}
