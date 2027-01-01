//! Capturing and posing the final killcam. The buffer and the clock keep their own
//! time: waiting for the post-kill frames still records, playing them does not.
use super::map::{child, num, real};
use super::view::GSSimWipeoutView;
use crate::killcam_stage::{GSSimKillcamRing, GSSimKillcamStage};
use crate::player_present::replay::GSSimRoundReplay;
use crate::stock::Stock;
use godot::classes::{Camera3D, Time};
use godot::prelude::*;

type Obj = Gd<Object>;
static KILLCAM: Stock = Stock::new("wo_killcam.gd", &["frame", "_apply", "is_playing"]);
static BUFFER: Stock = Stock::new("gs_killcam_buffer.gd", &["push_frame"]);
static FRAMING: Stock = Stock::new("gs_killcam_framing.gd", &["place"]);

fn players(host: &Obj) -> Option<godot::builtin::AnyDictionary> {
    if let Some(client) = child(host, "_client") {
        return Some(child(&client, "game")?.get("players").to());
    }
    let read = host.get("players_fn").to::<Callable>();
    if !read.is_valid() {
        return None;
    }
    read.call(&[]).try_to().ok()
}

pub(super) fn capture(host: &mut Obj) {
    if KILLCAM.own(host) & 1 != 0 || !KILLCAM.extends(host) {
        host.call("frame", &[]);
        return;
    }
    let Ok(mut replay) = host.get("_replay").try_to::<Gd<GSSimRoundReplay>>() else {
        return;
    };
    let Some(mut buffer) = child(host, "buffer") else {
        return;
    };
    if let Some(cam) = child(host, "killcam") {
        let state = num(&cam, "state");
        if state != 0 && state != 1 {
            return;
        }
    }
    let Some(players) = players(host) else { return };
    let now = if child(host, "_client").is_some() {
        Time::singleton().get_ticks_usec() as f64 / 1_000_000.
    } else {
        host.get("now_fn")
            .to::<Callable>()
            .call(&[])
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
    };
    let row = replay.bind_mut().record(players, None, false, 2);
    if BUFFER.own(&buffer) != 0 {
        buffer.call("push_frame", vslice![now, row]);
    } else if let Ok(mut ring) = buffer.get("_ring").try_to::<Gd<GSSimKillcamRing>>() {
        ring.bind_mut().push(now, row);
    }
}

fn framing(host: &mut Obj, camera: &Gd<Camera3D>) -> Option<Obj> {
    if let Some(framing) = child(host, "_framing") {
        return Some(framing);
    }
    let mut class = child(host, "_framing_class")?;
    let world = if camera.is_inside_tree() {
        camera.get_world_3d()
    } else {
        None
    };
    let framing = class
        .call("new", vslice![world, num(host, "world_mask")])
        .try_to::<Obj>()
        .ok()?;
    host.set("_framing", &framing.to_variant());
    Some(framing)
}

fn apply(host: &mut Obj, sample: VarDictionary) {
    if KILLCAM.own(host) & 2 != 0 {
        host.call("_apply", vslice![sample]);
        return;
    }
    let Ok(replay) = host.get("_replay").try_to::<Gd<GSSimRoundReplay>>() else {
        return;
    };
    let Some(players) = players(host) else { return };
    let Some(cam) = child(host, "killcam") else {
        return;
    };
    let Ok(mut camera) = host.get("camera").try_to::<Gd<Camera3D>>() else {
        return;
    };
    let kill = cam.get("_kill").to::<VarDictionary>();
    let data = kill
        .get("data")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let id = |key: &str| {
        data.get(key)
            .map(|v| GString::from(&v.to_string()))
            .unwrap_or_default()
    };
    let mode = child(host, "_client").map_or_else(
        || {
            host.get("camera_mode_fn")
                .to::<Callable>()
                .call(&[])
                .try_to_relaxed::<i64>()
                .unwrap_or_default()
        },
        |client| num(&client, "_killcam_camera"),
    );
    if !camera.is_current() {
        camera.make_current();
    }
    let seen = replay.bind().pose(
        players,
        sample,
        id("killer"),
        id("victim"),
        mode == 1,
        host.get("_touched").to(),
        VarDictionary::new(),
        Callable::invalid(),
        2,
    );
    let posed = seen.get("posed").unwrap_or_default().to::<VarArray>();
    #[cfg(feature = "figure")]
    if let Ok(batch) = host
        .get("_figures")
        .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
    {
        crate::figure_batch::GSSimFigureBatch::animate(
            batch,
            posed.at(1).to(),
            posed.at(2).to(),
            posed.at(3).to(),
            -1,
        );
    } else {
        host.call("_animate", vslice![posed]);
    }
    #[cfg(not(feature = "figure"))]
    host.call("_animate", vslice![posed]);
    let Some(eye) = seen.get("eye").and_then(|v| v.try_to::<Transform3D>().ok()) else {
        return;
    };
    let Some(mut framing) = framing(host, &camera) else {
        return;
    };
    if let Some(mut probe) = child(&framing, "probe") {
        probe.set("collision_mask", &host.get("world_mask"));
    }
    let fov = real(host, "_base_fov");
    let target = seen.get("target").unwrap_or_default();
    let delta = host.clone().cast::<Node>().get_process_delta_time();
    let pose = if FRAMING.own(&framing) != 0 {
        framing
            .call("place", vslice![mode, eye, fov, target, delta])
            .to::<VarDictionary>()
    } else if mode == 1
        && let Ok(stage) = host.get("_camera_stage").try_to::<Gd<GSSimKillcamStage>>()
    {
        stage.bind().behind(framing, eye, fov, target, delta)
    } else {
        vdict! {"transform"=>eye,"fov"=>fov}
    };
    camera.set_global_transform(pose.get("transform").unwrap_or_default().to());
    camera.set_fov(pose.get("fov").unwrap_or_default().to());
}

#[godot_api(secondary)]
impl GSSimWipeoutView {
    #[func]
    fn replay_frame(mut host: Obj) {
        let _entered = crate::stock::entered(&host, "frame");
        capture(&mut host);
    }
    #[func]
    fn apply_replay(&self, sample: VarDictionary, mut host: Obj) {
        apply(&mut host, sample);
    }
}
