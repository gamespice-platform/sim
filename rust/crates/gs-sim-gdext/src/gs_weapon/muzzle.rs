//! Weapon muzzle bridge, including spare replacement and the aimed pose.
use crate::gs_fx::muzzle::flash;
use godot::classes::{Object, Script, Time};
use godot::prelude::*;
use godot::tools::try_load;
type Fx = Gd<Node3D>;
type Obj = Gd<Object>;
const BRIDGE: &str = "res://addons/gs_weapon/bridge/gs_weapon_muzzle.gd";
const CONFIG: &str = "res://addons/gs_fx/core/gs_muzzle_flash_config.gd";
fn tuned(script: &mut Gd<Script>) -> Option<Obj> {
    let props = [
        ("light_scale", "_applied_scale"),
        ("light_color", "_applied_color"),
        ("light_range", "_applied_range"),
        ("flash_color", "_applied_core"),
        ("flash_edge_color", "_applied_edge"),
        ("emission_scale", "_applied_emission"),
        ("world_scale", "_applied_world"),
        ("first_person_scale", "_applied_fp"),
    ];
    if let Ok(config) = script.get("_config").try_to::<Obj>()
        && props
            .iter()
            .all(|(name, key)| script.get(*name) == script.get(*key))
    {
        return Some(config);
    }
    let mut cfg = try_load::<Script>(CONFIG)
        .ok()?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    for (name, key) in props {
        let value = script.get(name);
        cfg.set(name, &value);
        script.set(key, &value);
    }
    script.set("_config", &cfg.to_variant());
    Some(cfg)
}

fn build(
    script: &mut Gd<Script>,
    art: &mut Gd<Script>,
    key: &GString,
    size: i64,
    first: bool,
) -> Option<Fx> {
    let mut flash = art.call("new", &[]).try_to::<Fx>().ok()?;
    flash.set("size", &size.to_variant());
    flash.set("first_person", &first.to_variant());
    let variant = [1i64, 4, 5, 6][key.hash_u32() as usize % 4];
    flash.set("variant", &variant.to_variant());
    flash.set("config", &tuned(script).to_variant());
    Some(flash)
}

fn key(size: i64, first: bool) -> GString {
    GString::from(&format!("{size}/{first}"))
}

fn warm(host: &mut Gd<Node>, size: i64, first: bool) -> bool {
    let (Ok(mut script), Ok(mut art)) = (
        try_load::<Script>(BRIDGE),
        try_load::<Script>(flash::SCRIPT),
    ) else {
        return false;
    };
    if size == 0 || !flash::available(&art) {
        return false;
    }
    let key = key(size, first);
    let mut spares = script.get("_spares").to::<VarDictionary>();
    if let Some(mut prior) = spares
        .get(&key)
        .and_then(|v| v.try_to::<Fx>().ok())
        .filter(Gd::is_instance_valid)
    {
        if prior.is_inside_tree() {
            return true;
        }
        prior.queue_free();
    }
    let Some(mut spare) = build(&mut script, &mut art, &key, size, first) else {
        return false;
    };
    spare.set("process_mode", &3i64.to_variant());
    host.add_child(&spare);
    spares.set(&key, &spare);
    script.set(
        "_warm_msec",
        &(Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    true
}

pub(crate) fn attach(
    parent: &mut Fx,
    category: &str,
    name: &str,
    first: bool,
    suppressed: bool,
) -> Option<Fx> {
    let mut art = try_load::<Script>(flash::SCRIPT).ok()?;
    if !flash::available(&art) {
        return None;
    }
    let size = flash::size(category, name, suppressed);
    if size == 0 {
        return None;
    }
    let mut script = try_load::<Script>(BRIDGE).ok()?;
    let key = key(size, first);
    let mut spares = script.get("_spares").to::<VarDictionary>();
    let spare = spares
        .remove(&key)
        .and_then(|v| v.try_to::<Fx>().ok())
        .filter(Gd::is_instance_valid);
    let node = if let Some(mut spare) = spare {
        spare.set("process_mode", &0i64.to_variant());
        if parent.is_inside_tree() {
            let id = parent.instance_id();
            let next = Callable::from_fn("warm_muzzle", move |_| {
                if let Ok(mut host) = Gd::<Node>::try_from_instance_id(id) {
                    warm(&mut host, size, first);
                }
            });
            parent
                .get_tree()
                .create_timer(0.0)
                .connect("timeout", &next);
        }
        if let Some(mut old) = spare.get_parent() {
            if old.instance_id() == parent.instance_id() {
                return Some(spare);
            }
            old.remove_child(&spare);
        }
        spare
    } else {
        build(&mut script, &mut art, &key, size, first)?
    };
    parent.add_child(&node);
    Some(node)
}

fn named(def: Option<Obj>) -> String {
    def.and_then(|def| def.get("params").to::<VarDictionary>().get("muzzle_flash"))
        .map_or_else(String::new, |name| name.stringify().to_string())
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWeaponMuzzle {}

#[godot_api]
impl GSSimWeaponMuzzle {
    #[func]
    fn attach(
        mut parent: Fx,
        category: GString,
        def: Option<Obj>,
        first: bool,
        suppressed: bool,
    ) -> Option<Fx> {
        attach(
            &mut parent,
            &category.to_string(),
            &named(def),
            first,
            suppressed,
        )
    }
    #[func]
    fn warm(
        mut host: Gd<Node>,
        category: GString,
        def: Option<Obj>,
        first: bool,
        suppressed: bool,
    ) -> bool {
        warm(
            &mut host,
            flash::size(&category.to_string(), &named(def), suppressed),
            first,
        )
    }
    #[func]
    pub(crate) fn fire(mut node: Fx) -> bool {
        flash::fire(&mut node)
    }
    #[func]
    pub(crate) fn aim(mut node: Fx, on: bool) {
        let Ok(script) = try_load::<Script>(BRIDGE) else {
            return;
        };
        let meta = "gs_weapon_flash_home";
        if !node.has_meta(meta) {
            let meta_now = node.get_position().to_variant();
            node.set_meta(meta, &meta_now);
        }
        let home = node.get_meta(meta).to::<Vector3>();
        let scale = if on {
            script.get("aim_scale").to::<f64>() as f32
        } else {
            1.0
        };
        let lift = if on {
            script.get("aim_lift").to::<f64>() as f32
        } else {
            0.0
        };
        node.set_scale(Vector3::ONE * scale);
        node.set_position(home + Vector3::UP * lift);
        flash::aim(&mut node, on);
    }
    #[func]
    fn tuned() -> Option<Obj> {
        tuned(&mut try_load::<Script>(BRIDGE).ok()?)
    }
}
