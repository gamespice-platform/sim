//! Zombie Zone's killcam while it replays (`zz_killcam.gd`): the frame between two recorded ones is put on the bodies,
//! the zombies' ghosts and the camera in one call. The script builds what is missing (a ghost, the camera's framing).

use std::collections::{HashMap, HashSet};

use godot::builtin::{Basis, EulerOrder, Transform3D, VarArray, VarDictionary};
use godot::classes::{Camera3D, Node, Node3D};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::killcam_stage::lerp_angle;
use crate::zz_tick::{Obj, as_obj, rows, usec};

/// The recorder's key for the zombies' rows.
const ZOMBIES: &str = "~zombies";
/// `GSKillViewRules.Camera.BEHIND`.
const BEHIND: i64 = 1;
/// `ZzZombieBody.Anim.DEAD`.
const DEAD: i64 = 18;
/// Eye heights of `ZzPlayer`: on the floor and standing.
const EYE_DOWN: f32 = 0.45;
const EYE_UP: f32 = 1.6256;

fn table(value: Option<Variant>) -> VarDictionary {
    value
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default()
}

fn field(row: &[Variant], at: usize) -> Variant {
    row.get(at).cloned().unwrap_or_default()
}

fn place(row: &[Variant], at: usize) -> Vector3 {
    field(row, at).try_to().unwrap_or_default()
}

fn node(value: &Variant) -> Option<Gd<Node3D>> {
    as_obj(value)?.try_cast().ok()
}

fn callable(of: &Obj, name: &str) -> Option<Callable> {
    of.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

fn lerp(from: f64, to: f64, way: f64) -> f64 {
    from + (to - from) * way
}

/// How one body stands in a frame.
struct Pose {
    feet: Vector3,
    /// Degrees, as recorded.
    yaw: f64,
    pitch: f64,
    speed: f64,
    shown: bool,
    downed: bool,
}

pub(crate) fn apply(killcam: Obj, sample: &VarDictionary) {
    let a = table(sample.get("a"));
    let b = table(sample.get("b"));
    let alpha = sample.get("alpha").map_or(0.0, |v| float(&v));
    static REPLAY: crate::stock::Stock = crate::stock::Stock::new("gs_killcam.gd", &["kill"]);
    let subject = obj(&killcam, "killcam")
        .map(|mut replay| {
            if REPLAY.extends(&replay) && REPLAY.own(&replay) == 0 {
                replay.get("_kill")
            } else {
                replay.call("kill", &[])
            }
        })
        .and_then(|kill| table(Some(kill)).get("data"))
        .and_then(|data| table(Some(data)).get("subject"))
        .map(|subject| subject.stringify())
        .unwrap_or_default();
    let mode = callable(&killcam, "camera_mode_fn").map_or(0, |mode| float(&mode.call(&[])) as i64);
    let Some(mut camera) =
        obj(&killcam, "camera").and_then(|camera| camera.try_cast::<Camera3D>().ok())
    else {
        return;
    };
    if !camera.is_current() {
        camera.make_current();
    }
    ghosts(
        &killcam,
        &a.get(ZOMBIES).unwrap_or_default(),
        &b.get(ZOMBIES).unwrap_or_default(),
        alpha,
    );

    let find = callable(&killcam, "player_for_fn");
    let late = alpha >= 0.5;
    let mut eye = None;
    for (id, to) in b.iter_shared() {
        let id_text = id.stringify();
        if id_text == ZOMBIES || id_text.is_empty() {
            continue;
        }
        let key = StringName::from(&id_text);
        let Some(player) = find
            .as_ref()
            .and_then(|find| as_obj(&find.call(&[key.to_variant()])))
        else {
            continue;
        };
        let to = rows(&to);
        let from = a.get(&id).map_or_else(|| to.clone(), |from| rows(&from));
        let either = |at| field(if late { &to } else { &from }, at).booleanize();
        let between = |at| lerp(float(&field(&from, at)), float(&field(&to, at)), alpha);
        let turned = lerp_angle(
            float(&field(&from, 1)).to_radians(),
            float(&field(&to, 1)).to_radians(),
            alpha,
        );
        let mut pose = Pose {
            feet: place(&from, 0).lerp(place(&to, 0), alpha as f32),
            yaw: turned.to_degrees(),
            pitch: between(2),
            speed: between(4),
            shown: either(3),
            downed: either(5),
        };
        if id_text == subject {
            let up = if pose.downed { EYE_DOWN } else { EYE_UP };
            let look = Vector3::new(
                pose.pitch.to_radians() as f32,
                pose.yaw.to_radians() as f32,
                0.0,
            );
            eye = Some(Transform3D::new(
                Basis::from_euler(EulerOrder::YXZ, look),
                pose.feet + Vector3::new(0.0, up, 0.0),
            ));
            // Behind the killer its own body is in shot, so it is drawn.
            pose.shown = mode == BEHIND;
            if !pose.shown {
                pose.pitch = 0.0;
                pose.speed = 0.0;
            }
        }
        body(&killcam, player, &pose);
    }
    if let Some(eye) = eye {
        film(&killcam, camera, eye, mode);
    }
}

/// The camera at the eye, or behind it, as the framing has it.
fn film(killcam: &Obj, mut camera: Gd<Camera3D>, eye: Transform3D, mode: i64) {
    let Some(mut framing) =
        obj(killcam, "_framing").or_else(|| as_obj(&killcam.clone().call("_make_framing", &[])))
    else {
        return;
    };
    if let Some(mut probe) = obj(&framing, "probe") {
        probe.set("collision_mask", &killcam.get("world_mask"));
    }
    let delta = killcam
        .clone()
        .try_cast::<Node>()
        .map_or(0.0, |node| node.get_process_delta_time());
    static FRAME: crate::stock::Stock =
        crate::stock::Stock::new("gs_killcam_framing.gd", &["place"]);
    if FRAME.extends(&framing) && FRAME.own(&framing) == 0 {
        let fov = num(killcam, "_base_fov");
        if mode != BEHIND {
            camera.set_global_transform(eye);
            camera.set_fov(fov as f32);
            return;
        }
        #[cfg(feature = "killview")]
        {
            let stage = crate::killcam_stage::GSSimKillcamStage::new_gd();
            let view = stage
                .bind()
                .behind(framing, eye, fov, Variant::nil(), delta);
            camera.set_global_transform(view.at("transform").to());
            camera.set_fov(float(&view.at("fov")) as f32);
            return;
        }
    }
    let view = framing.call(
        "place",
        &[
            mode.to_variant(),
            eye.to_variant(),
            killcam.get("_base_fov"),
            Variant::nil(),
            delta.to_variant(),
        ],
    );
    let view = table(Some(view));
    if let Some(at) = view.get("transform").and_then(|at| at.try_to().ok()) {
        camera.set_global_transform(at);
    }
    if let Some(fov) = view.get("fov") {
        camera.set_fov(float(&fov) as f32);
    }
}

fn present_ghost(view: &mut Obj, delta: f64, anim: i64, flags: i64) {
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    {
        static VIEW: crate::stock::Stock =
            crate::stock::Stock::new("zz_zombie_view.gd", &["present"]);
        if VIEW.extends(view)
            && VIEW.own(view) == 0
            && let Ok(core) = view
                .get("_core")
                .try_to::<Gd<crate::zz::view::GSSimZombieView>>()
        {
            let every = obj(view, "lod").map_or(1, |lod| lod.get("offscreen_every").to());
            crate::zz::view::present_one(
                &core,
                delta,
                anim,
                flags,
                view.get("lod_code").to(),
                every,
            );
            return;
        }
    }
    view.call("present", vslice![delta, anim, flags]);
}

/// Zombies are drawn as ghosts of the recorded rows: the live bodies are where the map ended.
fn ghosts(killcam: &Obj, a: &Variant, b: &Variant, alpha: f64) {
    let mut killcam = killcam.clone();
    let now = usec() as f64 / 1_000_000.0;
    let delta = (now - num(&killcam, "_last_real")).clamp(0.0, 0.1);
    killcam.set("_last_real", &now.to_variant());
    let Ok(held) = killcam.get("_ghosts").try_to::<VarDictionary>() else {
        return;
    };
    let key_of = |row: &[Variant]| float(&field(row, 0)) as i64;
    let before: HashMap<i64, Vec<Variant>> = rows(a)
        .iter()
        .map(rows)
        .map(|row| (key_of(&row), row))
        .collect();
    let mut seen = HashSet::new();
    for to in rows(b).iter().map(rows) {
        let key = key_of(&to);
        seen.insert(key);
        let from = before.get(&key).unwrap_or(&to);
        let ghost = held.get(key).unwrap_or_else(|| {
            killcam.call("_ghost", &[key.to_variant(), field(&to, 1), field(&to, 2)])
        });
        let ghost = table(Some(ghost));
        if let Some(mut root) = ghost.get("root").as_ref().and_then(node) {
            let turned = lerp_angle(float(&field(from, 4)), float(&field(&to, 4)), alpha);
            root.set_global_position(place(from, 3).lerp(place(&to, 3), alpha as f32));
            root.set_global_rotation(Vector3::new(0.0, turned as f32, 0.0));
        }
        if let Some(mut view) = ghost.get("view").as_ref().and_then(as_obj) {
            present_ghost(&mut view, delta, field(&to, 5).to(), field(&to, 6).to());
        }
    }
    // Gone from the frame: it died, so it falls where it stood and stays down.
    for (key, ghost) in held.iter_shared() {
        if seen.contains(&(float(&key) as i64)) {
            continue;
        }
        if let Some(mut view) = table(Some(ghost)).get("view").as_ref().and_then(as_obj) {
            present_ghost(&mut view, delta, DEAD, 0);
        }
    }
}

fn body(killcam: &Obj, mut player: Obj, pose: &Pose) {
    let mut figure = node(&player.get("figure"));
    if figure.is_none() && pose.shown {
        // Builds the figure the way a normal frame would, then this frame's pose overrides it.
        let colour = callable(killcam, "colour_fn")
            .map(|colour| colour.call(&[player.to_variant()]))
            .unwrap_or_default();
        let presenter = player.get_script().and_then(|script| {
            script
                .get("_presenter")
                .try_to::<Gd<crate::zz_present::GSSimZzPresent>>()
                .ok()
        });
        static PLAYER: crate::stock::Stock =
            crate::stock::Stock::new("zz_player.gd", &["present_body"]);
        if let Some(presenter) =
            presenter.filter(|_| PLAYER.extends(&player) && PLAYER.own(&player) == 0)
        {
            presenter.bind().body(
                player.clone(),
                false,
                pose.feet,
                colour.to(),
                false,
                Variant::nil(),
            );
        } else {
            player.call("present_body", vslice![false, pose.feet, colour]);
        }
        figure = node(&player.get("figure"));
    }
    let Some(mut figure) = figure else {
        return;
    };
    if let Ok(mut touched) = killcam.get("_touched").try_to::<VarDictionary>()
        && !touched.contains_key(&player.to_variant())
    {
        let mut was = VarArray::new();
        was.push(&figure.get_transform().to_variant());
        was.push(&figure.is_visible().to_variant());
        touched.set(&player.to_variant(), &was.to_variant());
        let person = figure.get("person");
        if pose.shown
            && let Some(mut person) = as_obj(&person)
        {
            person.call("animate", &[pose.speed.to_variant(), 0.1_f64.to_variant()]);
        }
    }
    figure.set_visible(pose.shown);
    if !pose.shown {
        return;
    }
    let mut motion = Dictionary::<GString, Variant>::new();
    motion.set("on_floor", &true.to_variant());
    motion.set("downed", &pose.downed.to_variant());
    motion.set("aim", &pose.pitch.to_radians().to_variant());
    let mut figure = figure.upcast::<Object>();
    thread_local! {
        static PRESENTER:Gd<crate::zz_present::GSSimZzPresent>=crate::zz_present::GSSimZzPresent::new_gd();
    }
    PRESENTER.with(|presenter| {
        let presenter = presenter.bind();
        presenter.set_motion(&mut figure, &motion);
        presenter.pose(
            &mut figure,
            pose.feet,
            pose.yaw.to_radians(),
            pose.speed,
            &Variant::nil(),
            None,
        );
    });
}
