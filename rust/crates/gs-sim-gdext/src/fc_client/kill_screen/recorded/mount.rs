//! Start a recorded view on a new camera and return its models to their pools on release.
use super::{GSSimFcKillScreen, GSSimFcKillViewNode, Script, obj, rig};
use crate::stock::Stock;
use godot::{
    classes::{Camera3D, Node, Node3D, node::ProcessMode},
    prelude::*,
};
type Model = Gd<Node3D>;
static VIEW: Stock = Stock::new(
    "fc_kill_pov_view.gd",
    &[
        "_start",
        "_end",
        "_take_rig",
        "_new_hands",
        "_new_fx",
        "_new_crosshair",
        "_new_label",
    ],
);
static RECOIL: Stock = Stock::new("fc_kill_pov_recoil.gd", &["clear"]);

fn read_id(screen: &Script) -> i64 {
    let Some(mut target) = obj(screen, "_replay_target") else {
        return 0;
    };
    if target.has_method("describe")
        && let Ok(data) = target.call("describe", &[]).try_to::<VarDictionary>()
        && let Some(killer) = data.get("killer")
    {
        return crate::net_glue::int(&killer);
    }
    let Some(mut buffer) = obj(&target, "buffer") else {
        return 0;
    };
    let data = if let Ok(ring) = buffer
        .get("_ring")
        .try_to::<Gd<crate::killcam_stage::GSSimKillcamRing>>()
    {
        ring.bind()
            .last_event(StringName::from("kill"), GString::new(), Variant::nil())
    } else if buffer.has_method("last_event") {
        buffer
            .call("last_event", vslice![StringName::from("kill")])
            .try_to()
            .unwrap_or_default()
    } else {
        return 0;
    };
    data.get("data")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|v| v.get("killer"))
        .map_or(0, |v| crate::net_glue::int(&v))
}

fn recoil(screen: &Script) {
    let Some(mut value) = obj(screen, "recoil") else {
        return;
    };
    if RECOIL.own(&value) != 0 {
        value.call("clear", &[]);
        return;
    }
    if let Some(mut class) = obj(&value, "_recoil").and_then(|old| old.get_script()) {
        value.set("_recoil", &class.call("new", &[]));
    }
    value.get("_state").call("clear", &[]);
    value.set("_id", &StringName::default().to_variant());
    value.set("_seq", &(-1f64).to_variant());
    value.set("_clock", &0f64.to_variant());
}
fn take(screen: &mut Script, weapon: &StringName) -> Option<Model> {
    if VIEW.own(screen) & 4 != 0 {
        return screen.call("_take_rig", vslice![*weapon]).try_to().ok();
    }
    let mut pool = screen.get("_rigs");
    let models = pool.to::<godot::builtin::AnyArray>();
    let row = obj(screen, "_replay_art")
        .and_then(|table| table.get("_table").to::<VarDictionary>().get(weapon));
    let mut pick = None;
    let mut exact = None;
    let mut spare = None;
    for (i, model) in models.iter_shared().enumerate() {
        let Ok(model) = model.try_to::<Model>() else {
            continue;
        };
        if !model.is_instance_valid() || model.is_queued_for_deletion() {
            continue;
        }
        let held = model.get("_id").to::<StringName>();
        if held.is_empty() {
            spare.get_or_insert(i);
        }
        if !weapon.is_empty() {
            if held == *weapon
                && row
                    .as_ref()
                    .is_none_or(|art| model.get("_source_art") == *art)
            {
                exact = Some(i);
                break;
            }
            if pick.is_none() {
                pick = Some(i);
            }
        }
    }
    if let Some(i) = exact.or(spare).or(pick) {
        return pool.call("pop_at", vslice![i as i64]).try_to().ok();
    }
    screen.call("_new_hands", &[]).try_to().ok()
}

fn detach(child: &Gd<Node>) {
    if let Some(mut parent) = child.get_parent() {
        parent.remove_child(child);
    }
}
fn spare(screen: &mut Script, field: &str, make: &str) -> Option<Script> {
    let item = obj(screen, field)
        .filter(|item| {
            item.is_instance_valid()
                && item
                    .clone()
                    .try_cast::<Node>()
                    .is_ok_and(|node| !node.is_queued_for_deletion())
        })
        .or_else(|| screen.call(make, &[]).try_to().ok());
    screen.set(field, &Variant::nil());
    item
}
pub(crate) fn start(screen: &mut Script, mut camera: Gd<Camera3D>, weapon: StringName) {
    if VIEW.own(screen) & 1 != 0 {
        screen.call("_start", vslice![camera, weapon]);
        return;
    }
    end(screen);
    screen.set("_camera", &camera.to_variant());
    let killer = read_id(screen);
    screen.set("_replay_killer", &killer.to_variant());
    recoil(screen);
    let Some(mut hands) = take(screen, &weapon) else {
        return;
    };
    screen.set("hands", &hands.to_variant());
    hands.set_process_mode(ProcessMode::INHERIT);
    hands.set_visible(true);
    hands.set_name("KillerHands");
    if let Some(feel) = obj(screen, "feel_rules") {
        hands.set("feel_rules", &feel.to_variant());
    }
    if hands.get("ads_rules") != screen.get("ads_rules") {
        hands.set("ads_rules", &screen.get("ads_rules"));
    }
    detach(&hands.clone().upcast());
    camera.add_child(&hands);
    hands.set_process(false);
    #[cfg(feature = "arms")]
    super::pool::mount(screen, camera.clone());
    if let Some(fx) =
        spare(screen, "_spare_fx", "_new_fx").and_then(|fx| fx.try_cast::<Node3D>().ok())
    {
        detach(&fx.clone().upcast());
        camera.add_child(&fx);
        screen.set("flashes", &fx.to_variant());
    }
    for (field, slot, make) in [
        ("crosshair", "_spare_crosshair", "_new_crosshair"),
        ("label", "_spare_label", "_new_label"),
    ] {
        if let Some(mut item) = spare(screen, slot, make) {
            if field == "label" {
                item.set("text", &GString::new().to_variant());
            }
            item.set("visible", &true.to_variant());
            screen.set(field, &item.to_variant());
        }
    }
    if let Some(mut timer) = screen
        .clone()
        .cast::<Node>()
        .get_tree_or_null()
        .map(|mut tree| tree.create_timer(0.5))
    {
        timer.connect("timeout", &screen.callable("prepare_spare"));
    }
}

pub(crate) fn end(screen: &mut Script) {
    if VIEW.own(screen) & 2 != 0 {
        screen.call("_end", &[]);
        return;
    }
    let mut parent = screen.clone().cast::<Node>();
    if let Some(mut hands) = obj(screen, "hands").and_then(|model| model.try_cast::<Node3D>().ok())
    {
        let callback = screen.get("_replay_hands").to::<Callable>();
        if callback.is_valid()
            && hands.has_signal("hands_reached")
            && hands.is_connected("hands_reached", &callback)
        {
            hands.disconnect("hands_reached", &callback);
        }
        rig::park(&mut parent, hands);
    }
    screen.set("hands", &Variant::nil());
    #[cfg(feature = "arms")]
    if let Some(mut arms) = obj(screen, "arms").and_then(|arms| arms.try_cast::<Node3D>().ok()) {
        detach(&arms.clone().upcast());
        arms.set_visible(false);
        crate::arms_tick::set_held(&mut arms, Variant::nil());
        super::pool::park(screen, screen.get("_arms_key").to(), arms);
    }
    screen.set("arms", &Variant::nil());
    screen.set("_arms_key", &GString::new().to_variant());
    screen.set("_grip", &Variant::nil());
    if let Some(mut state) =
        obj(screen, "_screen").and_then(|v| v.try_cast::<GSSimFcKillScreen>().ok())
    {
        state.bind_mut().reset();
    }
    if let Some(mut fx) = obj(screen, "flashes") {
        crate::gs_weapon::sounds::stop_flashes(&mut fx);
        if let Ok(mut node) = fx.try_cast::<Node>() {
            detach(&node);
            if obj(screen, "_spare_fx").is_some() || !parent.is_inside_tree() {
                node.queue_free();
            } else {
                parent.add_child(&node);
                screen.set("_spare_fx", &node.to_variant());
            }
        }
    }
    screen.set("flashes", &Variant::nil());
    for (field, slot) in [("crosshair", "_spare_crosshair"), ("label", "_spare_label")] {
        if let Some(mut item) = obj(screen, field) {
            item.set("visible", &false.to_variant());
            screen.set(slot, &item.to_variant());
        }
        screen.set(field, &Variant::nil());
    }
    if let Some(mut camera) = obj(screen, "_camera").filter(|cam| cam.is_instance_valid()) {
        camera.set_meta("fc_replay_camera", &false.to_variant());
    }
    screen.set("_camera", &Variant::nil());
}

#[godot_api(secondary)]
impl GSSimFcKillViewNode {
    #[func]
    fn start_view(&mut self, camera: Gd<Camera3D>, weapon: StringName) {
        let mut view = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        start(&mut view, camera, weapon);
    }
    #[func]
    fn _end(&mut self) {
        let _entered = crate::stock::entered(&self.to_gd(), "_end");
        let mut view = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        end(&mut view);
    }
}
