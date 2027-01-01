//! The final killcam records the live bodies before a replay redraws them.
use super::{
    GSSimKillcam, GSSimKillcamStage, IDLE, Obj, WAITING, child, pose_sample, present, restore,
};
use crate::stock::Stock;
use godot::classes::{Camera3D, Engine, Node};
use godot::prelude::*;

static HOST: Stock = Stock::new(
    "gs_killcam_host.gd",
    &["frame", "repose", "_record", "pose", "is_playing"],
);

static CAM: Stock = Stock::new("gs_killcam.gd", &["is_active"]);
static VIEW: Stock = Stock::new("gs_killview_client.gd", &["is_active"]);
static SHOWN: Stock = Stock::new("gs_killview_player.gd", &["is_active"]);

pub(crate) fn playing(host: &Obj) -> bool {
    if !HOST.extends(host) || HOST.own(host) & 16 != 0 {
        return host.clone().call("is_playing", &[]).booleanize();
    }
    child(host, "killcam").is_some_and(|c| cam_active(&c))
}

/// `GSKillcam.is_active`.
pub(crate) fn cam_active(cam: &Obj) -> bool {
    if !CAM.extends(cam) || CAM.own(cam) != 0 {
        return cam.clone().call("is_active", &[]).booleanize();
    }
    cam.get("state").to::<i64>() != IDLE
}

/// `GSKillViewClient.is_active`: whether a kill view's replay is on screen.
pub(crate) fn view_active(view: &Obj) -> bool {
    if !VIEW.extends(view) || VIEW.own(view) != 0 {
        return view.clone().call("is_active", &[]).booleanize();
    }
    let Some(shown) = child(view, "kv") else {
        return false;
    };
    if !SHOWN.extends(&shown) || SHOWN.own(&shown) != 0 {
        return shown.clone().call("is_active", &[]).booleanize();
    }
    child(&shown, "killcam").is_some_and(|c| cam_active(&c))
}

pub(crate) fn frame(host: &mut Obj) {
    if !HOST.extends(host) || HOST.own(host) & 1 != 0 {
        host.call("frame", &[]);
        return;
    }
    frame_stock(host);
}

fn frame_stock(host: &mut Obj) {
    if !playing(host)
        || child(host, "killcam").is_some_and(|cam| cam.get("state").to::<i64>() == WAITING)
    {
        if HOST.own(host) & 4 != 0 {
            host.call("_record", &[]);
        } else {
            GSSimKillcamStage::new_gd()
                .bind()
                .record_frame(host.clone());
        }
    }
    repose(host);
}

pub(crate) fn repose(host: &mut Obj) {
    if !HOST.extends(host) || HOST.own(host) & 2 != 0 {
        host.call("repose", &[]);
        return;
    }
    repose_stock(host);
}
fn repose_stock(host: &mut Obj) {
    let now = Engine::singleton().get_process_frames() as i64;
    let drawn_later = host.get("_posed_after").to::<i64>() == now - 1;
    host.set("_reposed_at", &now.to_variant());
    let sample = host.get("_again").to::<VarArray>();
    if drawn_later || sample.len() != 3 {
        return;
    }
    host.set("_reposing", &true.to_variant());
    if HOST.own(host) & 8 != 0 {
        host.call("pose", &[sample.at(0), sample.at(1), sample.at(2)]);
    } else {
        pose_sample(host, sample.at(0).to(), sample.at(1), sample.at(2));
    }
    host.set("_reposing", &false.to_variant());
}

#[godot_api(secondary)]
impl GSSimKillcam {
    #[func]
    fn host_frame(mut host: Obj) {
        frame_stock(&mut host);
    }

    #[func]
    fn host_repose(mut host: Obj) {
        repose_stock(&mut host);
    }

    #[func]
    fn host_pose(
        mut host: Obj,
        sample: VarDictionary,
        killer: Variant,
        victim: Variant,
    ) -> VarDictionary {
        pose_sample(&mut host, sample, killer, victim)
    }

    #[func]
    fn host_restore(mut host: Obj) {
        super::restore_stock(&mut host);
    }

    #[func]
    fn host_started(&self, _kill: VarDictionary, mut host: Obj) {
        let Ok(mut camera) = host.get("camera").try_to::<Gd<Camera3D>>() else {
            return;
        };
        let before = host
            .clone()
            .try_cast::<Node>()
            .ok()
            .filter(|n| n.is_inside_tree())
            .and_then(|n| n.get_viewport())
            .and_then(|v| v.get_camera_3d());
        host.set("_previous_camera", &before.to_variant());
        if let Some(previous) = before.filter(|c| *c != camera) {
            camera.set_fov(previous.get_fov());
            camera.set_cull_mask(
                previous.get_cull_mask() | host.get("camera_cull_extra").to::<i64>() as u32,
            );
        }
        host.set("_base_fov", &camera.get_fov().to_variant());
        if let Some(mut framing) = child(&host, "_framing") {
            framing.call("reset", &[]);
        }
        camera.make_current();
        let mut hidden = host.get("_hidden").to::<VarDictionary>();
        for value in host
            .get("hide_while_playing")
            .to::<VarArray>()
            .iter_shared()
        {
            if let Ok(mut node) = value.try_to::<Obj>()
                && !node.get("visible").is_nil()
            {
                hidden.set(&node, &node.get("visible"));
                node.set("visible", &false.to_variant());
            }
        }
    }

    #[func]
    fn host_eye(&self, sample: VarDictionary, mut host: Obj) {
        let Some(cam) = child(&host, "killcam") else {
            return;
        };
        let kill = cam.get("_kill").to::<VarDictionary>();
        let Some(data) = kill
            .get("data")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            return;
        };
        let id = |key: &str| data.get(key).unwrap_or_else(|| host.get("no_id"));
        let (killer, victim) = (id("killer"), id("victim"));
        let posed = if HOST.own(&host) & 8 != 0 {
            host.call("pose", vslice![sample, killer, victim])
                .to::<VarDictionary>()
        } else {
            pose_sample(&mut host, sample, killer, victim)
        };
        let Ok(mut camera) = host.get("camera").try_to::<Gd<Camera3D>>() else {
            return;
        };
        if !camera.is_current() {
            camera.make_current();
        }
        let Some(eye) = posed
            .get("eye")
            .and_then(|v| v.try_to::<Transform3D>().ok())
        else {
            return;
        };
        let fov = host.get("_base_fov").to::<f64>();
        let behind = host
            .get("camera_mode_fn")
            .try_to::<Callable>()
            .ok()
            .is_some_and(|f| f.call(&[]).to::<i64>() == 1);
        let (at, fov) = if behind {
            let mask = host.get("world_mask");
            let framing = if let Some(framing) = child(&host, "_framing") {
                framing
            } else {
                let Some(framing) =
                    super::new("GSKillcamFraming", vslice![camera.get_world_3d(), mask])
                else {
                    return;
                };
                host.set("_framing", &framing.to_variant());
                framing
            };
            if let Some(mut probe) = child(&framing, "probe") {
                probe.set("collision_mask", &mask);
            }
            let placed = GSSimKillcamStage::new_gd().bind().behind(
                framing,
                eye,
                fov,
                posed.get("target").unwrap_or_default(),
                camera.get_process_delta_time(),
            );
            (
                placed.at("transform").to::<Transform3D>(),
                placed.at("fov").to::<f64>(),
            )
        } else {
            (eye, fov)
        };
        camera.set_global_transform(at);
        camera.set_fov(fov as f32);
        let aux = posed
            .get("aux")
            .unwrap_or_else(|| PackedFloat32Array::new().to_variant());
        present(
            &host,
            vdict! {"camera"=>&camera,"aux"=>&aux,"fov"=>camera.get_fov(),"behind"=>behind},
        );
    }

    #[func]
    fn host_finished(&self, skipped: bool, mut host: Obj) {
        present(&host, VarDictionary::new());
        restore(&mut host);
        let mut hidden = host.get("_hidden").to::<VarDictionary>();
        for (key, visible) in hidden.iter_shared() {
            if let Ok(mut node) = key.try_to::<Obj>() {
                node.set("visible", &visible);
            }
        }
        hidden.clear();
        if let Ok(mut camera) = host.get("_previous_camera").try_to::<Gd<Camera3D>>() {
            camera.make_current();
        }
        host.set("_previous_camera", &Variant::nil());
        host.emit_signal("over", vslice![skipped]);
    }
}
