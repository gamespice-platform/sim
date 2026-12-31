//! Reuse the killer's hands or suspend a warm-up while the next killer takes priority.
use super::{GSSimFcKillScreen, GSSimFcKillViewNode, Script, obj};
use crate::arms_tick::build;
use crate::view_follow::dress;
use godot::classes::{Camera3D, CanvasLayer, Node3D, Time};
use godot::prelude::*;
type Rig = Gd<Node3D>;
const ARMS: &str = "res://addons/gs_player_char/nodes/gs_player_view_arms.gd";

fn live(value: &Variant) -> Option<Rig> {
    value
        .try_to::<Rig>()
        .ok()
        .filter(|rig| rig.is_instance_valid() && !rig.is_queued_for_deletion())
}
fn layer(screen: &Script) -> Gd<CanvasLayer> {
    screen.clone().cast()
}
fn pool(screen: &Script) -> VarArray {
    let mut pool = screen.get("_parked_arms").to::<VarArray>();
    for i in (0..pool.len()).rev() {
        let entry = pool.at(i).to::<VarArray>();
        if live(&entry.at(1)).is_none() {
            pool.remove(i);
        }
    }
    pool
}
fn park(screen: &Script, key: GString, rig: Rig) {
    let mut pool = pool(screen);
    for i in (0..pool.len()).rev() {
        let entry = pool.at(i).to::<VarArray>();
        if entry.at(0).to::<GString>() == key && entry.at(1) != rig.to_variant() {
            if let Some(old) = live(&entry.at(1)) {
                old.free();
            }
            pool.remove(i);
        }
    }
    pool.push(&varray![key, rig].to_variant());
    while pool.len() > 4 {
        let old = pool.remove(0).to::<VarArray>();
        if let Some(rig) = live(&old.at(1)) {
            rig.free();
        }
    }
}
fn resume(screen: &mut Script) {
    let aside = screen.get("_aside_arms").to::<VarArray>();
    if aside.is_empty() {
        return;
    }
    screen.set("_building_key", &aside.at(0));
    screen.set("_building_arms", &live(&aside.at(1)).to_variant());
    screen.set("_aside_arms", &VarArray::new().to_variant());
}
pub(super) fn step(screen: &mut Script) {
    if let Some(mut rig) = live(&screen.get("_building_arms")) {
        if !build::step(&mut rig) {
            return;
        }
        layer(screen).remove_child(&rig);
        park(screen, screen.get("_building_key").to(), rig);
    }
    screen.set("_building_arms", &Variant::nil());
    resume(screen);
}
fn finish(screen: &mut Script, key: &GString) {
    let aside = screen.get("_aside_arms").to::<VarArray>();
    if !aside.is_empty() && aside.at(0).to::<GString>() == *key {
        let old = screen.get("_building_arms");
        let old_key = screen.get("_building_key");
        resume(screen);
        if live(&old).is_some() {
            screen.set("_aside_arms", &varray![old_key, old].to_variant());
        }
    }
    let clock = Time::singleton();
    let limit = clock.get_ticks_msec() + 200;
    while obj(screen, "_building_arms").is_some()
        && screen.get("_building_key").to::<GString>() == *key
        && clock.get_ticks_msec() < limit
    {
        step(screen);
    }
}
fn decorate(screen: &Script, rig: &mut Rig, key: &GString, look: &Script) {
    let override_look = dress::arm_set(screen);
    let worn = key.to_string().contains('|') && override_look.is_none();
    rig.set("_override", &override_look.to_variant());
    let hide = if worn {
        Callable::from_object_method(&*rig, "not_arm")
    } else {
        Callable::invalid()
    };
    rig.set("hide_vertex_fn", &hide.to_variant());
    if let Some(script) = obj(screen, "_replay_arms") {
        dress::dress(&script, rig.upcast_mut(), &look.get("body").to());
    }
}
fn new(screen: &Script, key: &GString, look: &Script) -> Option<Rig> {
    let mut cls = try_load::<godot::classes::Script>(ARMS).ok()?;
    let mut rig = cls.call("new", &[]).try_to::<Rig>().ok()?;
    if let Some(mut tuning) = obj(screen, "_replay_arms") {
        tuning.call("tune", &vslice![rig]);
    }
    rig.set("hide_until_fitted", &true.to_variant());
    decorate(screen, &mut rig, key, look);
    layer(screen).add_child(&rig);
    Some(rig)
}
fn begin(screen: &mut Script, key: GString, look: Script) {
    let Some(mut rig) = new(screen, &key, &look) else {
        return;
    };
    build::begin(&mut rig, Some(look.clone()), 1.8);
    screen.set("_building_arms", &rig.to_variant());
    screen.set("_building_key", &key.to_variant());
    let mut bodies = screen.get("_built_bodies");
    bodies.call("set", &vslice![look.get("body"), true]);
}
pub(super) fn prepare(screen: &mut Script, id: i64) {
    let mut node = layer(screen);
    let Some(rules) = obj(screen, "rules") else {
        return;
    };
    if id == 0
        || !node.is_inside_tree()
        || live(&screen.get("arms")).is_some()
        || obj(screen, "hands").is_some()
    {
        return;
    }
    let Some(mut warm) = obj(screen, "_replay_warm") else {
        return;
    };
    warm.call("begin_killer_gun", &vslice![screen, id]);
    let rigs = screen.get("_rigs").to::<godot::builtin::AnyArray>();
    if rigs.is_empty() || !live(&rigs.at(0)).is_some_and(|rig| rig.has_signal("hands_reached")) {
        return;
    }
    let Ok(mut class) = try_load::<godot::classes::Script>("res://game/fc_kill_pov_arms.gd") else {
        return;
    };
    let who = class.call("look_for", &vslice![rules, id]).to::<VarArray>();
    let key = who.at(0).to::<GString>();
    if pool(screen)
        .iter_shared()
        .any(|row| row.to::<VarArray>().at(0).to::<GString>() == key)
    {
        return;
    }
    if let Some(rig) = obj(screen, "_building_arms") {
        let current = screen.get("_building_key");
        if current.to::<GString>() == key || !screen.get("_aside_arms").to::<VarArray>().is_empty()
        {
            screen.set("_next_killer", &id.to_variant());
            node.set_process(true);
            return;
        }
        screen.set("_aside_arms", &varray![current, rig].to_variant());
        screen.set("_building_arms", &Variant::nil());
    }
    begin(screen, key, who.at(1).to());
    node.set_process(obj(screen, "_building_arms").is_some());
}
fn mount(screen: &mut Script, mut cam: Gd<Camera3D>) {
    let Some(mut hands) = obj(screen, "hands").filter(|rig| rig.has_signal("hands_reached")) else {
        return;
    };
    let who = screen.call("_killer_look", &[]).to::<VarArray>();
    let key = who.at(0).to::<GString>();
    let look = who.at(1).to::<Script>();
    finish(screen, &key);
    let mut pool = pool(screen);
    let mut exact = None;
    let mut stock = None;
    for i in 0..pool.len() {
        let entry = pool.at(i).to::<VarArray>();
        let built = entry.at(0).to::<GString>();
        if built == key {
            exact = Some(i);
            break;
        }
        if built.is_empty() && stock.is_none() {
            stock = Some(i);
        }
    }
    let pick = exact.or(stock).or_else(|| (pool.len() >= 4).then_some(0));
    let mut rig = if let Some(i) = pick {
        let entry = pool.remove(i).to::<VarArray>();
        let mut rig = entry.at(1).to::<Rig>();
        let previous = rig.get("_override");
        decorate(screen, &mut rig, &key, &look);
        if exact.is_none() || previous != rig.get("_override") {
            build::build(&mut rig, Some(look), 1.8);
        }
        rig
    } else {
        let Some(mut rig) = new(screen, &key, &look) else {
            return;
        };
        build::build(&mut rig, Some(look), 1.8);
        rig
    };
    screen.set("_arms_key", &key.to_variant());
    screen.set("arms", &rig.to_variant());
    rig.set_name("KillerArms");
    rig.set_visible(true);
    if let Some(mut parent) = rig.get_parent() {
        parent.remove_child(&rig);
    }
    cam.add_child(&rig);
    if !rig.has_meta("fc_own_lean") {
        rig.set_meta("fc_own_lean", &rig.get("max_lean"));
    }
    screen.set("_own_lean", &rig.get_meta("fc_own_lean"));
    screen.set("_has_min_depth", &true.to_variant());
    screen.set("_has_draw_depth", &true.to_variant());
    screen.set("_depth", &1f64.to_variant());
    screen.set("_pose", &StringName::default().to_variant());
    if let Ok(native) = screen.get("_screen").try_to::<Gd<GSSimFcKillScreen>>()
        && let Some(follow) = native.bind().follow.clone()
    {
        follow
            .bind()
            .size_hands(rig.upcast_ref(), hands.clone(), 0., &StringName::default());
    }
    let callback = screen.get("_replay_hands").to::<Callable>();
    if callback.is_valid() && !hands.is_connected("hands_reached", &callback) {
        hands.connect("hands_reached", &callback);
    }
}

#[godot_api(secondary)]
impl GSSimFcKillViewNode {
    #[func]
    fn prepare_killer_arms(&mut self, id: i64) {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        prepare(&mut screen, id);
    }
    #[func]
    fn _step_arms(&mut self) -> bool {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        step(&mut screen);
        false
    }
    #[func]
    fn _begin_arms(&mut self, key: GString, look: Script) {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        begin(&mut screen, key, look);
    }
    #[func]
    fn spare_arms(&mut self, look: Script) -> Option<Rig> {
        let screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let mut rig = new(&screen, &GString::new(), &look)?;
        build::build(&mut rig, Some(look), 1.8);
        layer(&screen).remove_child(&rig);
        Some(rig)
    }
    #[func]
    fn _prune_arms(&self) {
        pool(&self.to_gd().upcast());
    }
    #[func]
    fn _park_arms(&mut self, key: GString, rig: Rig) {
        let screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        park(&screen, key, rig);
    }
    #[func]
    fn _mount_arms(&mut self, cam: Gd<Camera3D>) {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        mount(&mut screen, cam);
    }
}
