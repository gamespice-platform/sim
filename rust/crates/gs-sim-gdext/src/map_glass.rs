//! A pane may belong to a breakable entity or have its own health. Both paths
//! hide its visual and keep the collision layers needed for a later repair.

use crate::map_io::GSSimMapIo;
use godot::classes::{
    AudioStream, AudioStreamPlayer, AudioStreamPlayer3D, CpuParticles3D, Material, QuadMesh,
    cpu_particles_3d::Parameter,
};
use godot::prelude::*;

use crate::map_movers::{flag, number, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;
static GLASS: Stock = Stock::new(
    "gs_map_glass.gd",
    &[
        "shot",
        "hurt",
        "apply_broken",
        "mend",
        "remove",
        "_shatter",
        "_vanish",
        "_burst",
        "_remember",
    ],
);
static WORLD: Stock = Stock::new("gs_map_world.gd", &["_effect"]);

pub(crate) fn effect(send: &Callable, name: &str, node: &Obj, on: bool) -> bool {
    if send.method_name() != Some(StringName::from("_effect"))
        || send.get_bound_arguments_count() != 0
    {
        return false;
    }
    let Some(world) = send.object() else {
        return false;
    };
    if !WORLD.extends(&world) || WORLD.own(&world) != 0 {
        return false;
    }
    if name == "sound"
        && let Ok(sounds) = world.get("sounds").try_to::<Gd<Node>>()
    {
        let target = node.get("targetname").stringify();
        let id = if target.is_empty() {
            GString::from(&format!("amb_{}", whole(node, "index")))
        } else {
            target
        };
        let path = NodePath::from(&id.to_string().replace(['.', ':', '@', '/', '"', '%'], "_"));
        if let Some(sound) = sounds
            .get_node_or_null(&path)
            .filter(|n| n.is_inside_tree())
        {
            if let Ok(mut player) = sound.clone().try_cast::<AudioStreamPlayer3D>() {
                if on {
                    player.play();
                } else {
                    player.stop();
                }
            } else if let Ok(mut player) = sound.try_cast::<AudioStreamPlayer>() {
                if on {
                    player.play();
                } else {
                    player.stop();
                }
            }
        }
    }
    if let Ok(fx) = world.get("effect_fn").try_to::<Callable>()
        && fx.is_valid()
    {
        fx.call(vslice![name, *node, on]);
    }
    true
}

fn remember(pane: &mut Gd<Node3D>) {
    let saved = pane.get("_whole").to::<VarArray>();
    if !saved.is_empty() {
        return;
    }
    let old = varray![
        &pane.get("health"),
        &pane.get("collision_layer"),
        &pane.get("collision_mask")
    ];
    pane.set("_whole", &old.to_variant());
}

pub(crate) fn vanish(pane: &mut Gd<Node3D>) {
    remember(pane);
    pane.set("_broken", &true.to_variant());
    pane.set("health", &0.0.to_variant());
    pane.set_deferred("collision_layer", &0.to_variant());
    pane.set_deferred("collision_mask", &0.to_variant());
    let mut visual = pane.get("visual").try_to::<Gd<Node3D>>().ok();
    if visual.is_none() && pane.is_inside_tree() {
        let model = pane.get("model");
        visual = pane
            .get_tree()
            .get_nodes_in_group("gs_map_glass_visual")
            .iter_shared()
            .find(|node| node.has_meta("model") && node.get_meta("model") == model)
            .and_then(|node| node.try_cast::<Node3D>().ok());
        if let Some(node) = &visual {
            pane.set("visual", &node.to_variant());
        }
    }
    if let Some(mut node) = visual {
        node.set_visible(false);
    }
}

fn restore(pane: &mut Gd<Node3D>) {
    let saved = pane.get("_whole").to::<VarArray>();
    if saved.len() < 3 {
        return;
    }
    pane.set("health", &saved.at(0));
    pane.set_deferred("collision_layer", &saved.at(1));
    pane.set_deferred("collision_mask", &saved.at(2));
    if let Ok(mut node) = pane.get("visual").try_to::<Gd<Node3D>>() {
        node.set_visible(true);
    }
    pane.set("_broken", &false.to_variant());
    pane.set("_whole", &VarArray::new().to_variant());
}

pub(crate) fn mend(pane: &mut Gd<Node3D>) {
    if GLASS.own(pane) & 8 != 0 || !GLASS.extends(pane) {
        pane.call("mend", &[]);
    } else {
        restore(pane);
    }
}

pub(crate) fn remove(pane: &mut Gd<Node3D>) {
    if GLASS.own(pane) & 0x150 != 0 || !GLASS.extends(pane) {
        pane.call("remove", &[]);
    } else if !flag(&pane.clone().upcast(), "_broken") {
        vanish(pane);
    }
}

fn burst(pane: &Gd<Node3D>, at: Vector3) {
    let Some(mut parent) = pane.get_parent() else {
        return;
    };
    let count = whole(&pane.clone().upcast(), "shard_count");
    if count > 0 {
        let mut particles = CpuParticles3D::new_alloc();
        let mut quad = QuadMesh::new_gd();
        quad.set_size(Vector2::new(0.07, 0.07));
        if let Ok(material) = pane
            .get("shard_material")
            .try_to::<Gd<Material>>()
            .or_else(|_| pane.get("_default_shards").try_to::<Gd<Material>>())
        {
            quad.set_material(&material);
        }
        particles.set_mesh(&quad);
        particles.set_amount(count as i32);
        particles.set_one_shot(true);
        particles.set_explosiveness_ratio(1.0);
        particles.set_lifetime(1.4);
        particles.set_direction(Vector3::DOWN);
        particles.set_spread(70.0);
        particles.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 0.6);
        particles.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 2.5);
        particles.set_gravity(Vector3::new(0.0, -9.8, 0.0));
        particles.set_param_min(Parameter::ANGULAR_VELOCITY, -360.0);
        particles.set_param_max(Parameter::ANGULAR_VELOCITY, 360.0);
        particles.set_emitting(true);
        parent.add_child(&particles);
        particles.set_global_position(at);
        pane.get_tree()
            .create_timer(1.9)
            .connect("timeout", &particles.callable("queue_free"));
    }
    if let Ok(stream) = pane.get("break_sound").try_to::<Gd<AudioStream>>() {
        let mut audio = AudioStreamPlayer3D::new_alloc();
        audio.set_stream(&stream);
        parent.add_child(&audio);
        audio.set_global_position(at);
        let finished = audio.callable("queue_free");
        audio.connect("finished", &finished);
        audio.play();
    }
}

fn shatter(pane: &mut Gd<Node3D>, at: Vector3, by: StringName) {
    if flag(&pane.clone().upcast(), "_broken") {
        return;
    }
    let at = if at == Vector3::ZERO {
        pane.get_global_position()
    } else {
        at
    };
    vanish(pane);
    if pane.is_inside_tree() {
        burst(pane, at);
    }
    pane.emit_signal("broken", vslice![at, by]);
}

pub(crate) fn broken(pane: &mut Gd<Node3D>, at: Vector3, by: StringName) {
    if GLASS.own(pane) & 0x1e4 != 0 || !GLASS.extends(pane) {
        pane.call("apply_broken", vslice![at, by]);
    } else {
        shatter(pane, at, by);
    }
}

fn hit(pane: &mut Gd<Node3D>, amount: f64, at: Vector3, by: StringName, attacker: Variant) -> bool {
    if flag(&pane.clone().upcast(), "_broken") {
        return false;
    }
    if let Ok(send) = pane.get("hurt_fn").try_to::<Callable>()
        && send.is_valid()
    {
        return send.call(vslice![amount, at, attacker]).booleanize();
    }
    if !flag(&pane.clone().upcast(), "authoritative") || amount <= 0.0 {
        return false;
    }
    remember(pane);
    let hp = number(&pane.clone().upcast(), "health") - amount;
    pane.set("health", &hp.to_variant());
    if hp > 0.0 {
        pane.emit_signal("damaged", vslice![hp, by]);
        return false;
    }
    shatter(pane, at, by);
    true
}

pub(crate) fn bullet(body: &Gd<Node>, amount: f64, point: Vector3, attacker: i64) -> Option<bool> {
    static BRUSH: Stock = Stock::new("gs_map_shot_body.gd", &["shot", "is_broken"]);
    if BRUSH.extends(body) && BRUSH.own(body) == 0 {
        if let Ok(mut io) = body.get("io").try_to::<Obj>() {
            crate::map_shots::hurt(
                &mut io,
                whole(&body.clone().upcast(), "index"),
                amount,
                point,
                attacker.to_variant(),
            );
        }
        return Some(false);
    }
    if !GLASS.extends(body) || GLASS.own(body) != 0 {
        return None;
    }
    let mut pane = body.clone().try_cast::<Node3D>().ok()?;
    hit(
        &mut pane,
        amount,
        point,
        "bullet".into(),
        attacker.to_variant(),
    );
    Some(!pane.is_instance_valid() || flag(&pane.clone().upcast(), "_broken"))
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn glass_hurt(
        mut pane: Gd<Node3D>,
        amount: f64,
        at: Vector3,
        by: StringName,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.glass_hurt");
        hit(&mut pane, amount, at, by, actor)
    }
    #[func]
    fn glass_break(mut pane: Gd<Node3D>, at: Vector3, by: StringName) {
        crate::calls::hit("GSSimMapIo.glass_break");
        shatter(&mut pane, at, by)
    }
    #[func]
    fn glass_remove(mut pane: Gd<Node3D>) {
        crate::calls::hit("GSSimMapIo.glass_remove");
        if !flag(&pane.clone().upcast(), "_broken") {
            vanish(&mut pane);
        }
    }
    #[func]
    fn glass_mend(mut pane: Gd<Node3D>) {
        crate::calls::hit("GSSimMapIo.glass_mend");
        restore(&mut pane)
    }
}
