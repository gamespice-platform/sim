//! Kill-view clip validation, camera handover and playback setup.
use godot::classes::object::ConnectFlags;
use super::{GSSimKillcam, GSSimKillcamRing, IDLE, WAITING};
pub(crate) mod host;
use crate::killcam_stage::GSSimKillcamStage;
use crate::stock::Stock;
use godot::classes::{Camera3D, Node, ProjectSettings, ResourceLoader};
use godot::prelude::*;

type Obj = Gd<Object>;

fn new(name: &str, args: &[Variant]) -> Option<Obj> {
    let row = ProjectSettings::singleton()
        .get_global_class_list()
        .iter_shared()
        .find(|row| row.get("class").is_some_and(|v| v.stringify() == name))?;
    let mut class = ResourceLoader::singleton().load(&row.get("path")?.stringify())?;
    class.call("new", args).try_to().ok()
}

fn child(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name).try_to().ok()
}

fn ring(buffer: &Obj) -> Option<Gd<GSSimKillcamRing>> {
    buffer.get("_ring").try_to().ok()
}

fn number(row: &VarDictionary, key: &str) -> i64 {
    row.get(key)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or_default()
}

fn fill(clip: &VarDictionary, buffer: &Obj) -> Result<(), &'static str> {
    let stride = match number(clip, "v") {
        2 => 19,
        3 => 23,
        _ => return Err("Not a kill view clip."),
    };
    let flat = clip
        .get("f")
        .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
        .ok_or("Not a kill view clip.")?;
    if flat.is_empty() || flat.len() % stride != 0 || flat.len() / stride > 4096 {
        return Err("A kill view clip of the wrong size.");
    }
    let mut ring = ring(buffer).ok_or("The kill view buffer is unavailable.")?;
    let mut ring = ring.bind_mut();
    let cursor = clip.get("cursor").is_some_and(|v| v.booleanize());
    for sample in flat.as_slice().chunks_exact(stride) {
        if !sample.iter().all(|n| n.is_finite()) {
            return Err("A kill view clip holds a non-finite number.");
        }
        let q = Quaternion::new(sample[4], sample[5], sample[6], sample[7]);
        if q.length_squared() < 0.0001 {
            return Err("A kill view clip holds a null rotation.");
        }
        let pos = Vector3::new(sample[1], sample[2], sample[3]);
        let cur = if cursor {
            Vector2::new(sample[9], sample[10])
        } else {
            Vector2::new(-1.0, -1.0)
        };
        let mut aux = PackedFloat32Array::from(&sample[11..]);
        aux.resize(12);
        let frame =
            vdict! {"p"=>pos, "q"=>q.normalized(), "fov"=>sample[8], "cur"=>cur, "aux"=>&aux};
        if !ring.push(f64::from(sample[0]), frame) {
            return Err("A kill view clip out of time order.");
        }
    }
    let data = vdict! {"killer"=>&clip.get("killer").unwrap_or_default(), "info"=>&clip.get("info").unwrap_or_else(|| VarDictionary::new().to_variant())};
    ring.note(0.0, StringName::from("kill"), data);
    Ok(())
}

fn kill_time(stage: &Obj, killer: i64, victim: i64) -> Option<f64> {
    if killer == 0 {
        return None;
    }
    let ring = ring(&child(stage, "buffer")?)?;
    let kills =
        ring.bind()
            .events_between(f64::NEG_INFINITY, f64::INFINITY, StringName::from("kill"));
    for event in kills.iter_shared().collect::<Vec<_>>().into_iter().rev() {
        let Some(data) = event
            .get("data")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        if number(&data, "killer") == killer && (victim == 0 || number(&data, "victim") == victim) {
            return event.get("time")?.try_to().ok();
        }
    }
    None
}

fn clip_player(player: &mut Obj, clip: &VarDictionary, info: &VarDictionary) -> Option<()> {
    let rules = child(player, "rules")?;
    if !rules.get("enabled").booleanize() {
        return None;
    }
    let mut buffer = new("GSKillcamBuffer", &[])?;
    buffer.set("window_seconds", &120.0.to_variant());
    buffer.set("max_frames", &4096i64.to_variant());
    fill(clip, &buffer).ok()?;
    let mut cam = if let Some(cam) = child(player, "killcam") {
        cam
    } else {
        let mut cam = new("GSKillcam", &[])?;
        player.set("killcam", &cam.to_variant());
        if let Some(frames) = child(player, "_frames") {
            let show = frames.callable("show").bindv(&varray![&*player]);
            cam.connect("frame_drawn", &show);
        }
        let finished = child(player, "_frames")?
            .callable("view_player_finished")
            .bindv(&varray![&*player]);
        cam.connect("finished", &finished);
        player
            .clone()
            .try_cast::<Node>()
            .ok()?
            .add_child(&cam.clone().try_cast::<Node>().ok()?);
        cam
    };
    cam.set("auto_process", &player.get("auto_process"));
    cam.set("wait_for_frames", &false.to_variant());
    for (key, source) in [
        ("max_seconds", "seconds"),
        ("pre_seconds", "lead_seconds"),
        ("post_seconds", "post_seconds"),
        ("slow_scale", "slowmo"),
        ("skip_allowed", "skip_allowed"),
        ("skip_grace", "skip_grace"),
    ] {
        cam.set(key, &rules.get(source));
    }
    let skip = PackedStringArray::from(&[rules.get("skip_action").stringify()][..]);
    cam.set("skip_actions", &skip.to_variant());
    let mut shown = info.duplicate_shallow();
    if !shown.contains_key("title") {
        shown.set("title", "KILL VIEW");
    }
    if !rules.get("skip_allowed").booleanize() {
        shown.set("hint", "");
    }
    let killer =
        ring(&buffer)?
            .bind()
            .last_event(StringName::from("kill"), GString::new(), Variant::nil());
    start(&mut cam, buffer, killer, shown)
}

fn start(cam: &mut Obj, buffer: Obj, kill: VarDictionary, info: VarDictionary) -> Option<()> {
    let clock = cam.get("_clock").try_to::<Gd<GSSimKillcam>>().ok()?;
    if cam.get("max_seconds").to::<f64>() <= 0.0 || cam.get("state").to::<i64>() != IDLE {
        return None;
    }
    let time = kill.get("time")?.to::<f64>();
    let ring = ring(&buffer)?;
    if ring.bind().frame_count() == 0 || ring.bind().oldest() > time {
        return None;
    }
    cam.set("buffer", &buffer.to_variant());
    cam.set("_kill", &kill.to_variant());
    cam.set("_kill_time", &time.to_variant());
    for key in ["_waited", "_elapsed", "_shown"] {
        cam.set(key, &0.0.to_variant());
    }
    cam.set("state", &WAITING.to_variant());
    let mut node = cam.clone().try_cast::<Node>().ok()?;
    if cam.get("show_banner").booleanize() {
        if child(cam, "banner").is_none() {
            let mut banner = new("GSKillcamBanner", &[])?;
            banner.set("icon_provider", &cam.get("icon_provider"));
            cam.set("banner", &banner.to_variant());
            node.add_child(&banner.try_cast::<Node>().ok()?);
        }
        if let Some(mut banner) = child(cam, "banner") {
            banner
                .connect_flags("skip_pressed", &cam.callable("request_skip"), ConnectFlags::ONE_SHOT);
        }
    }
    if let Some(mut banner) = child(cam, "banner") {
        banner.call("present", vslice![info]);
        if let Some(mut button) = child(&banner, "skip_button") {
            button.set("visible", &cam.get("skip_allowed"));
        }
    }
    clock.bind().start(&mut node);
    Some(())
}

pub(crate) fn play(view: &mut Obj, clip: VarDictionary, info: VarDictionary) -> bool {
    static CLIENT: Stock = Stock::new("gs_killview_client.gd", &["play"]);
    if !CLIENT.extends(view) || CLIENT.own(view) != 0 {
        return view.call("play", vslice![clip, info]).booleanize();
    }
    play_stock(view, clip, info).is_some()
}

fn play_stock(view: &mut Obj, clip: VarDictionary, info: VarDictionary) -> Option<()> {
    let mut player = child(view, "kv")?;
    let mut parent = view.clone().try_cast::<Node>().ok();
    while let Some(node) = parent {
        if node.has_meta("gs_load_gate")
            && let Ok(mut gate) = node.get_meta("gs_load_gate").try_to::<Obj>()
        {
            static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
            let open = if GATE.extends(&gate) && GATE.own(&gate) == 0 {
                gate.get("_state").to::<i64>() == 2
            } else {
                gate.call("is_open", &[]).booleanize()
            };
            if !open {
                return None;
            }
            break;
        }
        parent = node.get_parent();
    }
    if child(&player, "killcam").is_some_and(|cam| cam.get("state").to::<i64>() != IDLE) {
        return None;
    }
    let camera = view.get("camera").try_to::<Gd<Camera3D>>().ok()?;
    let before = camera
        .get_viewport()?
        .get_camera_3d()
        .filter(|c| *c != camera);
    let killer = number(&clip, "killer");
    let victim = number(&info, "victim_id");
    let stage = child(view, "stage");
    let time = stage
        .as_ref()
        .and_then(|s| kill_time(s, killer, victim))
        .unwrap_or(f64::NAN);
    view.set("_killer", &killer.to_variant());
    view.set("_victim", &victim.to_variant());
    view.set("_kill_at", &time.to_variant());
    view.set("_posed", &VarDictionary::new().to_variant());
    if child(view, "_framing").is_none() && child(&player, "rules")?.get("camera").to::<i64>() == 1
    {
        let mask = stage.map_or(1, |s| s.get("world_mask").to::<i64>());
        let framing = new("GSKillcamFraming", vslice![camera.get_world_3d(), mask])?;
        view.set("_framing", &framing.to_variant());
    }
    if let Some(mut framing) = child(view, "_framing") {
        framing.call("reset", &[]);
    }
    static PLAYER: Stock = Stock::new("gs_killview_player.gd", &["play_clip", "_build_killcam"]);
    if !PLAYER.extends(&player) || PLAYER.own(&player) != 0 {
        let result = player
            .call("play_clip", vslice![clip, info])
            .try_to::<Obj>()
            .ok()?;
        if !result.get("ok").booleanize() {
            return None;
        }
    } else {
        clip_player(&mut player, &clip, &info)?;
    }
    view.set("_previous_camera", &before.to_variant());
    if let Some(previous) = before {
        camera.clone().set_cull_mask(previous.get_cull_mask());
    }
    if let Ok(hide) = view.get("hide_fn").try_to::<Callable>()
        && hide.is_valid()
        && let Ok(nodes) = hide.call(&[]).try_to::<VarArray>()
    {
        let mut hidden = view.get("_hidden").to::<VarDictionary>();
        for value in nodes.iter_shared() {
            if let Ok(mut node) = value.try_to::<Obj>()
                && !node.get("visible").is_nil()
            {
                hidden.set(&node, &node.get("visible"));
                node.set("visible", &false.to_variant());
            }
        }
    }
    Some(())
}

#[godot_api(secondary)]
impl GSSimKillcam {
    #[func]
    fn read_clip(clip: VarDictionary, buffer: Obj) -> GString {
        match fill(&clip, &buffer) {
            Ok(()) => GString::new(),
            Err(text) => GString::from(text),
        }
    }

    #[func]
    fn play_view(mut view: Obj, clip: VarDictionary, info: VarDictionary) -> bool {
        play_stock(&mut view, clip, info).is_some()
    }

    #[func]
    fn view_state(&self, aux: PackedFloat32Array, mut view: Obj) {
        view.set("_aux", &aux.to_variant());
    }

    #[func]
    fn view_respawn(&self, mut view: Obj) {
        view.emit_signal("respawn_requested", &[]);
    }

    #[func]
    fn view_player_finished(&self, skipped: bool, mut player: Obj) {
        player.emit_signal("finished", vslice![skipped]);
        if skipped {
            player.emit_signal("respawn_requested", &[]);
            if let Ok(f) = player.get("respawn_fn").try_to::<Callable>()
                && f.is_valid()
            {
                f.call(&[]);
            }
        }
    }

    #[func]
    fn view_moment(&self, elapsed: f64, mut view: Obj) {
        let time = view.get("_kill_at").to::<f64>() + elapsed;
        let posed = if let Some(mut stage) = child(&view, "stage")
            && !time.is_nan()
        {
            pose(&mut stage, time, view.get("_killer"), view.get("_victim"))
        } else {
            VarDictionary::new()
        };
        view.set("_posed", &posed.to_variant());
    }

    #[func]
    fn view_eye(
        &self,
        mut at: Transform3D,
        mut fov: f64,
        cursor: Vector2,
        has_cursor: bool,
        view: Obj,
    ) {
        let Ok(mut camera) = view.get("camera").try_to::<Gd<Camera3D>>() else {
            return;
        };
        if !camera.is_current() {
            camera.make_current();
        }
        let behind = child(&view, "kv")
            .and_then(|p| child(&p, "rules"))
            .is_some_and(|r| r.get("camera").to::<i64>() == 1);
        if behind && let Some(framing) = child(&view, "_framing") {
            let target = view
                .get("_posed")
                .to::<VarDictionary>()
                .get("target")
                .unwrap_or_default();
            let step = view
                .clone()
                .try_cast::<Node>()
                .ok()
                .map_or(0.0, |n| n.get_process_delta_time());
            let placed = GSSimKillcamStage::new_gd()
                .bind()
                .behind(framing, at, fov, target, step);
            at = placed.at("transform").to();
            fov = placed.at("fov").to();
        }
        camera.set_global_transform(at);
        camera.set_fov(fov.clamp(20.0, 150.0) as f32);
        if let Some(mut crosshair) = child(&view, "crosshair") {
            crosshair.set("visible", &(has_cursor && !behind).to_variant());
            crosshair.set("at", &cursor.to_variant());
            let data = vdict! {"camera"=>&camera,"aux"=>&view.get("_aux"),"fov"=>camera.get_fov(),"cursor"=>cursor,"behind"=>behind,"crosshair"=>&crosshair};
            present(&view, data);
        }
    }

    #[func]
    fn view_finished(&self, skipped: bool, mut view: Obj) {
        if let Some(mut crosshair) = child(&view, "crosshair") {
            crosshair.set("visible", &false.to_variant());
        }
        present(&view, VarDictionary::new());
        if let Some(mut stage) = child(&view, "stage") {
            restore(&mut stage);
        }
        view.set("_posed", &VarDictionary::new().to_variant());
        let mut hidden = view.get("_hidden").to::<VarDictionary>();
        for (key, visible) in hidden.iter_shared() {
            if let Ok(mut node) = key.try_to::<Obj>() {
                node.set("visible", &visible);
            }
        }
        hidden.clear();
        if let Ok(mut camera) = view.get("_previous_camera").try_to::<Gd<Camera3D>>() {
            camera.make_current();
        }
        view.set("_previous_camera", &Variant::nil());
        view.emit_signal("over", vslice![skipped]);
    }
}

fn present(view: &Obj, data: VarDictionary) {
    if let Ok(f) = view.get("present_fn").try_to::<Callable>()
        && f.is_valid()
    {
        f.call(vslice![data]);
    }
}

static HOST: Stock = Stock::new(
    "gs_killcam_host.gd",
    &[
        "pose_at",
        "pose",
        "_draw_in_one",
        "_cull_view",
        "restore_bodies",
    ],
);

fn pose(host: &mut Obj, time: f64, killer: Variant, victim: Variant) -> VarDictionary {
    if !HOST.extends(host) || HOST.own(host) & 15 != 0 {
        return host.call("pose_at", vslice![time, killer, victim]).to();
    }
    let Some(buffer) = child(host, "buffer").and_then(|b| ring(&b)) else {
        return VarDictionary::new();
    };
    let sample = buffer.bind().sample(time);
    if sample.is_empty() {
        return sample;
    }
    pose_sample(host, sample, killer, victim)
}

fn pose_sample(
    host: &mut Obj,
    sample: VarDictionary,
    killer: Variant,
    victim: Variant,
) -> VarDictionary {
    let time = sample.get("time").and_then(|v| v.try_to_relaxed::<f64>().ok());
    let callable = |key: &str| {
        host.get(key)
            .try_to::<Callable>()
            .unwrap_or_else(|_| Callable::invalid())
    };
    let behind = callable("camera_mode_fn")
        .call(&[])
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
        == 1;
    let drawn = if callable("apply_pose_fn").is_valid()
        && let Some(time) = time
    {
        child(host, "poses")
            .and_then(|b| ring(&b))
            .map_or_else(VarDictionary::new, |r| r.bind().sample(time))
    } else {
        VarDictionary::new()
    };
    let mut again = host.get("_again").to::<VarArray>();
    let first = again.is_empty();
    again.clear();
    again.push(&sample.to_variant());
    again.push(&killer);
    again.push(&victim);
    let frame = godot::classes::Engine::singleton().get_process_frames() as i64;
    if !host.get("_reposing").booleanize() && host.get("_reposed_at").to::<i64>() == frame {
        host.set("_posed_after", &frame.to_variant());
    }
    let native = GSSimKillcamStage::new_gd();
    let cull = if host.get("cull_unseen").booleanize()
        && !first
        && drawn
            .get("a")
            .is_some_and(|a| !a.to::<VarDictionary>().is_empty())
    {
        host.clone()
            .try_cast::<Node>()
            .ok()
            .map_or_else(VarArray::new, |n| native.bind().view(n))
    } else {
        VarArray::new()
    };
    let hook = host
        .get("draw_fn")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    let stock = [
        ("place_body_fn", "place_for"),
        ("apply_pose_fn", "apply_for"),
        ("event_fn", "event_for"),
    ]
    .iter()
    .all(|(key, default)| host.get(*key) == host.get(*default));
    let mut left = host.get("_left").to::<VarDictionary>();
    let mut partial = false;
    if hook.is_valid() && stock {
        left.clear();
        #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
        let native = crate::fc_server::killcam_log::capture::native(&hook, "draw_bodies");
        #[cfg(not(all(feature = "remote_render", feature = "world_hold", feature = "pose")))]
        let native: Option<()> = None;
        let culled = if native.is_some() {
            #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
            {
                crate::fc_server::killcam_log::capture::draw(
                    host.clone(),
                    drawn.clone(),
                    cull.clone(),
                    left.clone(),
                )
            }
            #[cfg(not(all(feature = "remote_render", feature = "world_hold", feature = "pose")))]
            {
                -1
            }
        } else {
            hook.call(vslice![*host, drawn, cull, left]).to::<i64>()
        };
        partial = culled >= 0;
        let count = host.get("poses_culled").to::<i64>() + culled.max(0);
        host.set("poses_culled", &count.to_variant());
    }
    native.bind().pose(
        host.clone(),
        sample,
        drawn,
        cull,
        varray![&killer, &victim, behind, &left, partial],
    )
}

fn restore(stage: &mut Obj) {
    if !HOST.extends(stage) || HOST.own(stage) & 16 != 0 {
        stage.call("restore_bodies", &[]);
        return;
    }
    restore_stock(stage);
}
fn restore_stock(stage: &mut Obj) {
    stage.get("_again").to::<VarArray>().clear();
    stage.get("_nodes").to::<VarDictionary>().clear();
    let mut touched = stage.get("touched").to::<VarDictionary>();
    if let Ok(f) = stage.get("restore_body_fn").try_to::<Callable>()
        && f.is_valid()
    {
        for (key, value) in touched.iter_shared() {
            if key.try_to::<Obj>().is_ok() {
                f.call(&[key, value]);
            }
        }
    }
    touched.clear();
}
