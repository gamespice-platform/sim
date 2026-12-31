//! Events from a map's point sounds start or replace the matching tween.
use super::{GSSimZzMechanics, Obj, Stock, obj, table};
use godot::classes::{Node, Tween};
use godot::prelude::*;

static DRIVER: Stock = Stock::new(
    "gs_map_sound_driver.gd",
    &[
        "handle", "_find", "_finite", "_prune", "_gain", "_pitch", "_tween",
    ],
);

fn find(driver: &Obj, data: &VarDictionary) -> Option<Gd<Node>> {
    let root = obj(driver, "root")?.try_cast::<Node>().ok()?;
    let id = data.get("entity").map_or(-1, |v| v.to::<i64>());
    if id >= 0 {
        for child in root.get_children().iter_shared() {
            if child
                .get_meta_ex("gs_map_entity")
                .default(&(-2i64).to_variant())
                .done()
                .to::<i64>()
                == id
            {
                return Some(child);
            }
        }
    }
    let name = data.get("name")?.stringify();
    if name.is_empty() {
        return None;
    }
    root.get_node_or_null(&NodePath::from(&name.validate_node_name()))
}

fn value(data: &VarDictionary, key: &str, default: f64) -> f64 {
    data.get(key)
        .map(|v| crate::game_frame::float(&v))
        .filter(|value| value.is_finite())
        .unwrap_or(default)
}

fn sound(driver: &mut Obj, kind: &str, data: &VarDictionary) {
    if !DRIVER.extends(driver) || DRIVER.own(driver) != 0 {
        driver.call("handle", vslice![kind, data]);
        return;
    }
    if !matches!(kind, "sound_spin" | "sound_fade") {
        return;
    }
    let Some(mut player) = find(driver, data) else {
        return;
    };
    let mut tweens = table(driver, "_tweens");
    for key in tweens.keys_array().iter_shared() {
        let id = key
            .to_string()
            .split(':')
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .and_then(InstanceId::try_from_i64);
        let valid = id.is_some_and(|id| Gd::<Object>::try_from_instance_id(id).is_ok())
            && tweens
                .get(&key)
                .and_then(|v| v.try_to::<Gd<Tween>>().ok())
                .is_some_and(|t| t.is_valid());
        if !valid {
            tweens.remove(&key);
        }
    }
    let key = format!("{}:{kind}", player.instance_id().to_i64());
    if let Some(mut current) = tweens
        .get(key.as_str())
        .and_then(|v| v.try_to::<Gd<Tween>>().ok())
        && current.is_valid()
    {
        current.kill();
    }
    let seconds = value(data, "seconds", 0.).clamp(0., 60.);
    let (property, from, to) = if kind == "sound_fade" {
        let scale = player
            .get_meta_ex("gs_map_gain_scale")
            .default(&1.0f64.to_variant())
            .done()
            .to::<f64>();
        let gain = |key: &str| 20. * (value(data, key, 1.) * scale).clamp(0.001, 4.).log10();
        ("volume_db", gain("from"), gain("to"))
    } else {
        let pitch = |key: &str| (value(data, key, 100.) / 100.).clamp(0.25, 4.);
        ("pitch_scale", pitch("from"), pitch("to"))
    };
    player.set(property, &from.to_variant());
    if seconds <= 0. || !player.is_inside_tree() {
        player.set(property, &to.to_variant());
        return;
    }
    if let Some(mut tween) = player.create_tween() {
        tween.tween_property(&player, property, &to.to_variant(), seconds);
        tweens.set(key, tween);
    }
}

#[godot_api(secondary)]
impl GSSimZzMechanics {
    #[func(gd_self)]
    fn bind_map(this: Gd<Self>, mut owner: Obj, map: Obj) {
        let args = varray![map];
        owner.connect(
            "state_changed",
            &this.callable("mover_changed").bindv(&args),
        );
        owner.connect("logic_event", &this.callable("map_event").bindv(&args));
        owner.connect("copy_changed", &this.callable("copy_changed").bindv(&args));
    }
    #[func]
    fn mover_changed(&self, index: i64, mut map: Obj) {
        map.emit_signal("mover_changed", vslice![index]);
    }
    #[func]
    fn copy_changed(&self, id: i64, model: i64, offset: Vector3, alive: bool, mut map: Obj) {
        map.emit_signal("copy_changed", vslice![id, model, offset, alive]);
    }
    #[func]
    fn map_event(&self, kind: GString, data: VarDictionary, mut map: Obj) {
        if let Some(mut driver) = obj(&map, "sound_driver") {
            sound(&mut driver, &kind.to_string(), &data);
        }
        map.emit_signal("logic_event", vslice![kind, data]);
    }
}
