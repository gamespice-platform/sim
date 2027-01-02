//! Held survivors, the camera's holder and the tongue between the bodies.
use super::{GSSimZzFrame, Obj, flight, floor, node3d, obj};
use crate::{
    stock::Stock,
    zz_asks::dict,
    zz_tick::{flag, int},
};
use godot::{
    classes::{CylinderMesh, MeshInstance3D, Node3D, TorusMesh},
    prelude::*,
};

static VIEW: Stock = Stock::new("zz_world_view.gd", &["pin", "unpin", "_build_tongue"]);

pub(super) fn player(client: &Obj, session: i64) -> Option<Gd<Node3D>> {
    if session == int(client, "_watch_id")
        && let Some(player) = node3d(client, "player")
    {
        return Some(player);
    }
    let game = obj(client, "game")?;
    dict(&game, "players")
        .get(&StringName::from(format!("u{session}").as_str()))?
        .try_to()
        .ok()
}

pub(super) fn session(client: &Obj, id: &StringName) -> i64 {
    if *id == "local" {
        int(client, "_watch_id")
    } else {
        GString::from(id.to_string().trim_start_matches('u')).to_int()
    }
}

fn tongue(view: &mut Obj, victim: Gd<Node3D>, holder: Gd<Node3D>) {
    if VIEW.own(view) & 4 != 0 {
        view.call("_build_tongue", vslice![victim, holder]);
        return;
    }
    let Some(mut scene) = floor::scene(view) else {
        return;
    };
    let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let flesh = floor::material(view, Color::from_rgb(0.86, 0.36, 0.44));
    let mut pieces = Array::new();
    for i in 0..10 {
        let mut piece = MeshInstance3D::new_alloc();
        piece.set_name(&format!("Tongue{i}"));
        let mut mesh = CylinderMesh::new_gd();
        let f = i as f32 / 10.;
        mesh.set_top_radius(0.08 - 0.035 * f);
        mesh.set_bottom_radius(0.085 - 0.035 * f);
        mesh.set_height(1.);
        mesh.set_radial_segments(6);
        mesh.set_rings(1);
        piece.set_mesh(&mesh);
        piece.set_material_override(&flesh);
        parent.add_child(&piece);
        pieces.push(&piece);
    }
    let mut knot = MeshInstance3D::new_alloc();
    let mut mesh = TorusMesh::new_gd();
    mesh.set_inner_radius(0.2);
    mesh.set_outer_radius(0.28);
    mesh.set_rings(10);
    mesh.set_ring_segments(6);
    knot.set_mesh(&mesh);
    knot.set_material_override(&flesh);
    parent.add_child(&knot);
    scene
        .bind_mut()
        .tongue(victim, holder, pieces, knot.upcast());
}

pub(super) fn unpin(view: &mut Obj, victim: &Gd<Node3D>) {
    if VIEW.own(view) & 2 != 0 {
        view.call("unpin", vslice![*victim]);
        return;
    }
    let Some(mut scene) = floor::scene(view) else {
        return;
    };
    if victim.is_instance_valid() {
        scene.bind_mut().cut(victim.clone());
    }
    if view.get("_lens_victim") != victim.to_variant() {
        return;
    }
    scene.bind_mut().leave_lens();
    if let (Some(mut lens), Some(holder)) =
        (node3d(view, "_lens_view"), node3d(view, "_lens_holder"))
        && lens
            .get_parent()
            .is_some_and(|p| p.instance_id() == view.instance_id())
    {
        lens.reparent_ex(&holder)
            .keep_global_transform(false)
            .done();
        lens.set_transform(Transform3D::IDENTITY);
    }
    for name in ["_lens_holder", "_lens_view", "_lens_victim"] {
        view.set(name, &Variant::nil());
    }
}

fn pin(
    view: &mut Obj,
    victim: Gd<Node3D>,
    holder: Option<Gd<Node3D>>,
    kind: &StringName,
    lens: bool,
) {
    if !VIEW.extends(view) || VIEW.own(view) & 1 != 0 {
        view.call("pin", vslice![victim, holder, *kind, lens]);
        return;
    }
    unpin(view, &victim);
    let Some(holder) = holder else { return };
    flight::sound(view, "call_help", victim.get_global_position());
    if lens && (*kind == "pounce" || *kind == "ride") {
        view.set("_lens_holder", &holder.to_variant());
        view.set("_lens_victim", &victim.to_variant());
        let node = holder
            .get_node_or_null("View")
            .and_then(|n| n.try_cast::<Node3D>().ok());
        view.set("_lens_view", &node.to_variant());
        if let Some(mut node) = node
            && let Some(mut scene) = floor::scene(view)
        {
            node.reparent(&view.clone().cast::<godot::classes::Node>());
            let tall = if node.has_method("describe")
                && crate::zz_own::says_again(&node.clone().upcast(), &["describe"])
            {
                node.call("describe", &[])
                    .to::<VarDictionary>()
                    .get("height")
                    .map_or(1.6, |v| v.to())
            } else {
                dict(&node.clone().upcast(), "_look")
                    .get("height")
                    .map_or(1.6, |v| v.to::<f64>())
            };
            scene.bind_mut().hold_at_lens(node, holder.clone(), tall);
        }
    }
    if *kind == "choke" {
        tongue(view, victim, holder);
    }
}

pub(super) fn shout(client: &Obj, text: &str, seconds: f64) {
    if let Some(mut hud) = obj(client, "hud") {
        if crate::zz_own::says_again(&hud, &["shout"]) {
            hud.call("shout", vslice![text, seconds]);
        } else if let Some(mut label) = obj(&hud, "_shout") {
            label.set("text", &text.to_variant());
            hud.set("_shout_for", &seconds.to_variant());
        }
    }
}

fn caught(client: &mut Obj, session: i64, holder: Option<Gd<Node3D>>, kind: StringName) {
    let own = session == int(client, "_watch_id");
    if let (Some(victim), Some(mut view)) = (player(client, session), obj(client, "world_view")) {
        pin(
            &mut view,
            victim,
            holder.clone(),
            &kind,
            own && !flag(client, "third_person"),
        );
    }
    if !own {
        return;
    }
    if kind == "eat"
        && let Some(holder) = holder
    {
        let at = holder.get_global_position() + Vector3::UP * 1.8
            - holder.get_global_basis().col_c() * 4.;
        if crate::zz_own::says_again(client, &["begin_end_camera"]) {
            client.call("begin_end_camera", vslice![at, 5.]);
        } else {
            client.set("_end_point", &at.to_variant());
            client.set("_end_left", &5f64.to_variant());
            client.set("_end_elapsed", &0f64.to_variant());
            client.set("_end_active", &true.to_variant());
        }
    }
    let text = match kind.to_string().as_str() {
        "pounce" => "POUNCED — SHOVE IT OFF",
        "choke" => "TONGUED — HELP!",
        "carry" => "CARRIED — HELP!",
        "ride" => "RIDDEN — HELP!",
        "grab" => "GRABBED — SHOOT IT!",
        "hold" => "GRABBED — SHOVE IT OFF!",
        "eat" => "BEING EATEN — SHOOT IT!",
        _ => "HELD",
    };
    shout(client, text, 2.);
}

fn released(client: &mut Obj, session: i64) {
    if session == int(client, "_watch_id") && flag(client, "_end_active") {
        client.set("_end_left", &0f64.to_variant());
    }
    if let (Some(victim), Some(mut view)) = (player(client, session), obj(client, "world_view")) {
        unpin(&mut view, &victim);
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn view_pin(
        mut view: Obj,
        victim: Option<Gd<Node3D>>,
        holder: Option<Gd<Node3D>>,
        kind: StringName,
        lens: bool,
    ) {
        let _entered = crate::stock::entered(&view, "pin");
        if let Some(victim) = victim {
            pin(&mut view, victim, holder, &kind, lens);
        }
    }
    #[func]
    fn view_unpin(mut view: Obj, victim: Option<Gd<Node3D>>) {
        let _entered = crate::stock::entered(&view, "unpin");
        if let Some(victim) = victim {
            unpin(&mut view, &victim);
        }
    }
    #[func]
    fn remote_pin(id: i64, npc: i64, kind: StringName, mut client: Obj) {
        let holder = obj(&client, "bridge").and_then(|mut bridge| {
            if crate::zz_own::says_again(&bridge, &["zombie_mirror"]) {
                return bridge.call("zombie_mirror", vslice![npc]).try_to().ok();
            }
            let mirror = dict(&bridge, "_zombie_mirrors")
                .get(npc)?
                .try_to::<Obj>()
                .ok()?;
            node3d(&mirror, "body")
        });
        caught(&mut client, id, holder, kind);
    }
    #[func]
    fn remote_unpin(id: i64, _why: StringName, mut client: Obj) {
        released(&mut client, id);
    }
    #[func]
    fn local_pin(victim: StringName, kind: StringName, _attacker: i64, mut client: Obj) {
        let holder = obj(&client, "game")
            .and_then(|game| obj(&game, "pins"))
            .and_then(|pins| crate::zz_asks::holder_of(&pins, &victim.to_variant()))
            .and_then(|npc| node3d(&npc, "node"));
        let id = session(&client, &victim);
        caught(&mut client, id, holder, kind);
    }
    #[func]
    fn local_unpin(victim: StringName, _kind: StringName, _why: StringName, mut client: Obj) {
        let id = session(&client, &victim);
        released(&mut client, id);
    }
}
