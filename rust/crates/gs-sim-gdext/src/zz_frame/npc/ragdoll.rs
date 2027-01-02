//! The game and pack bodies share a yard. Pack sides are translated
//! only for the copy, then the original names, skins and effects return.
use super::{GSSimZzFrame, Obj, core, obj};
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, Node, Node3D, Skeleton3D, Skin};
use godot::prelude::*;

static RULES: Stock = Stock::new("gs_player_ragdoll_rules.gd", &["effective_style"]);
static YARD: Stock = Stock::new("gs_player_ragdolls.gd", &["cap", "standing_count"]);
static VIEW: Stock = Stock::new("zz_zombie_view_base.gd", &["go_limp", "drawn_velocity"]);

pub(super) fn hidden(rules: &Obj) -> bool {
    if RULES.extends(rules) && RULES.own(rules) == 0 {
        return rules.get("style").to::<i64>() == 3;
    }
    let style = rules.clone().call("effective_style", &[]).to::<i64>();
    let hide = crate::stock::constant(rules, "Style")
        .and_then(|v| v.to::<VarDictionary>().get("HIDE"))
        .map_or(-1, |v| v.to::<i64>());
    style == hide
}

fn stock(view: &Gd<Node3D>) -> bool {
    view.get_script()
        .is_some_and(|s| s.get_path().to_string().ends_with("/zz_zombie_view.gd"))
}

fn skeleton(view: &Gd<Node3D>) -> Option<Gd<Skeleton3D>> {
    let model = view.get("_model").try_to::<Gd<Node>>().ok()?;
    model
        .find_children_ex("*")
        .type_("Skeleton3D")
        .owned(false)
        .done()
        .get(0)?
        .try_cast()
        .ok()
}

fn role(name: &str) -> i64 {
    #[cfg(feature = "ragdoll")]
    return crate::ragdoll::bodies::scan::role(name);
    #[cfg(not(feature = "ragdoll"))]
    {
        let Some(mut class) = crate::zz_tick::global("GSPlayerRagdoll") else {
            return 6;
        };
        class.call("role_of_name", vslice![name]).to()
    }
}

fn bone(name: &str) -> String {
    if let Some(side) = name.chars().last().filter(|c| matches!(c, 'L' | 'R'))
        && role(name) == 6
    {
        return format!("{}_{side}", name[..name.len() - 1].trim_end_matches('_'));
    }
    name.to_string()
}

fn can(view: &Gd<Node3D>) -> bool {
    if stock(view) {
        return true;
    }
    let Some(sk) = skeleton(view) else {
        return false;
    };
    let mut found = 0u8;
    for i in 0..sk.get_bone_count() {
        let name = bone(&sk.get_bone_name(i).to_string());
        let role = role(&name);
        if (0..6).contains(&role) {
            found |= 1 << role;
        }
    }
    found == 0x3f
}

fn limp(view: &Gd<Node3D>) {
    let Ok(mut sk) = view.get("_skeleton").try_to::<Gd<Skeleton3D>>() else {
        return;
    };
    let dead = view.get("_dead_bones").to::<VarDictionary>();
    let shapes = view.get("_shape_bones").to::<VarDictionary>();
    for key in shapes.keys_array().iter_shared() {
        let scale = dead.get(&key).map_or(Vector3::ONE, |v| v.to());
        sk.set_bone_pose_scale(key.to(), scale);
    }
    for (key, scale) in dead.iter_shared() {
        sk.set_bone_pose_scale(key.to(), scale.to());
    }
    if sk.has_meta("gs_npc_collapsed_bones") {
        for key in sk
            .get_meta("gs_npc_collapsed_bones")
            .to::<VarArray>()
            .iter_shared()
        {
            sk.set_bone_pose_scale(key.to(), Vector3::ONE * 0.001);
        }
    }
}

fn spawn(yard: &mut Obj, view: &mut Gd<Node3D>, death: &Obj) -> bool {
    let velocity = if let Some(core) = core(view) {
        core.bind().velocity()
    } else {
        view.call("drawn_velocity", &[]).to()
    };
    #[cfg(feature = "ragdoll")]
    return !crate::ragdoll::bodies::live::spawn(yard, view, death, velocity).is_nil();
    #[cfg(not(feature = "ragdoll"))]
    !yard
        .call("spawn", vslice![*view, *death, velocity])
        .is_nil()
}

fn place(yard: &mut Obj, view: &mut Gd<Node3D>, death: &Obj) -> bool {
    if VIEW.own(view) & 1 != 0 {
        view.call("go_limp", &[]);
    } else {
        limp(view)
    }
    if stock(view) {
        return spawn(yard, view, death);
    }
    let Some(mut sk) = skeleton(view) else {
        return false;
    };
    let Ok(model) = view.get("_model").try_to::<Gd<Node>>() else {
        return false;
    };
    let mut effects = Vec::new();
    for child in view.get_children().iter_shared() {
        if let Ok(mut effect) = child.try_cast::<Node3D>()
            && effect.instance_id() != model.instance_id()
            && effect.is_visible()
        {
            effect.set_visible(false);
            effects.push(effect);
        }
    }
    let mut names = Vec::new();
    for i in 0..sk.get_bone_count() {
        let old = sk.get_bone_name(i);
        let new = bone(&old.to_string());
        if new != old.to_string() {
            sk.set_bone_name(i, &GString::from(&new));
            names.push((i, old));
        }
    }
    let mut skins = Vec::new();
    for node in model
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(old) = mesh.get_skin() else { continue };
        let Some(mut skin) = old
            .duplicate_resource_ex()
            .done_or_null()
            .and_then(|s| s.try_cast::<Skin>().ok())
        else {
            continue;
        };
        for i in 0..skin.get_bind_count() {
            let name = skin.get_bind_name(i);
            if !name.is_empty() {
                skin.set_bind_name(i, &StringName::from(bone(&name.to_string()).as_str()));
            }
        }
        mesh.set_skin(&skin);
        skins.push((mesh, old));
    }
    let made = spawn(yard, view, death);
    for (mut mesh, old) in skins {
        mesh.set_skin(&old);
    }
    for (index, old) in names {
        sk.set_bone_name(index, &old);
    }
    for mut effect in effects {
        effect.set_visible(true);
    }
    made
}

fn full(yard: &mut Obj, rules: &Obj) -> bool {
    #[cfg(feature = "ragdoll")]
    if YARD.extends(yard)
        && YARD.own(yard) == 0
        && let Ok(node) = yard.clone().try_cast::<Node3D>()
    {
        let count = crate::ragdoll::bodies::live::live(yard)
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .filter(|b| !b.get("expiring").booleanize())
            .count();
        return count >= crate::ragdoll::drop::cap(&node, rules);
    }
    let count = yard.call("standing_count", &[]).to::<i64>();
    count >= yard.call("cap", &[]).to::<i64>()
}

pub(super) fn drop(world: &Obj, view: &mut Gd<Node3D>, death: &Obj) -> bool {
    let Some(mut yard) = obj(world, "ragdolls") else {
        return false;
    };
    let Some(mut rules) = obj(&yard, "rules") else {
        return false;
    };
    if !rules.get("enabled").booleanize()
        || full(&mut yard, &rules)
        || !can(view)
        || !view.is_inside_tree()
        || !view.is_visible()
    {
        return false;
    }
    rules.set("collision_mask", &world.get("ragdoll_mask"));
    place(&mut yard, view, death)
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn zombie_ragdoll(world: Obj, mut view: Gd<Node3D>, death: Obj) -> bool {
        drop(&world, &mut view, &death)
    }
    #[func]
    fn can_ragdoll(view: Gd<Node3D>) -> bool {
        can(&view)
    }
    #[func]
    fn ragdoll_bone(name: GString) -> GString {
        GString::from(&bone(&name.to_string()))
    }
    #[func]
    fn drop_zombie(mut yard: Obj, mut view: Gd<Node3D>, death: Obj) -> bool {
        place(&mut yard, &mut view, &death)
    }
    #[func]
    fn go_limp(view: Gd<Node3D>) {
        limp(&view)
    }
}
