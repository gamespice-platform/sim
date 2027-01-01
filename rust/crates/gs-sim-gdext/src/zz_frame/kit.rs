//! The held supply and the armed grenade, shared by local simulation
//! and the bridge. A supply follows the current gun through rearming.
use super::{GSSimZzFrame, Obj, floor, int, node3d, obj, pins};
use godot::classes::{
    AudioStream, AudioStreamPlayer3D, BoxMesh, CapsuleMesh, CylinderMesh, MeshInstance3D, Node3D,
    OmniLight3D, ResourceLoader, Script, StandardMaterial3D, base_material_3d::ShadingMode,
};
use godot::prelude::*;

fn paint(colour: Color) -> Gd<StandardMaterial3D> {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(colour);
    mat.set_roughness(0.85);
    mat
}

fn limb(radius: f32, height: f32, colour: Color, angle: f32) -> Gd<MeshInstance3D> {
    let mut mesh = CapsuleMesh::new_gd();
    mesh.set_radius(radius);
    mesh.set_height(height);
    mesh.set_material(&paint(colour));
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(&mesh);
    node.set_rotation_degrees(Vector3::RIGHT * angle);
    node
}

fn hand(at: Vector3, turn: f32) -> Gd<Node3D> {
    let mut hand = Node3D::new_alloc();
    hand.set_position(at);
    hand.set_rotation_degrees(Vector3::UP * turn);
    hand.add_child(&limb(0.032, 0.11, Color::from_rgb(0.62, 0.45, 0.35), 75.));
    let mut arm = limb(0.042, 0.36, Color::from_rgb(0.2, 0.22, 0.18), 68.);
    arm.set_position(Vector3::new(0., -0.075, 0.18));
    hand.add_child(&arm);
    hand
}

fn follow(view: &mut Gd<Node3D>) {
    let held = !view.get("_item").to::<StringName>().is_empty();
    let mut visible = false;
    if let Some(mut gun) = node3d(&view.clone().upcast(), "_gun") {
        let mut rotation = gun.get_rotation();
        rotation.y = if held { std::f32::consts::PI } else { 0. };
        gun.set_rotation(rotation);
        visible = held && gun.is_visible();
    }
    view.set_visible(visible);
}

fn item(view: &mut Gd<Node3D>, item: &StringName) {
    view.set("_item", &item.to_variant());
    for mut node in view.get_children().iter_shared() {
        view.remove_child(&node);
        node.queue_free();
    }
    follow(view);
    if item.is_empty() {
        return;
    }
    let kit = *item == "medkit";
    let mut model = if let Some(mut model) = floor::model(&view.clone().upcast(), &item.to_string()) {
        model.set_scale(Vector3::ONE * if kit { 0.6 } else { 0.75 });
        model
    } else {
        let mut mesh = BoxMesh::new_gd();
        mesh.set_size(if kit {
            Vector3::new(0.24, 0.09, 0.17)
        } else {
            Vector3::new(0.055, 0.1, 0.055)
        });
        mesh.set_material(&paint(if kit {
            Color::from_rgb(0.92, 0.92, 0.9)
        } else {
            Color::from_rgb(0.95, 0.6, 0.15)
        }));
        let mut model = MeshInstance3D::new_alloc();
        model.set_mesh(&mesh);
        model.upcast()
    };
    model.set_rotation_degrees(Vector3::new(12., -20., 0.));
    view.add_child(&model);
    view.add_child(&hand(
        Vector3::new(if kit { 0.07 } else { 0. }, -0.05, 0.05),
        18.,
    ));
    if kit {
        view.add_child(&hand(Vector3::new(-0.13, -0.03, 0.03), -18.));
    }
}

fn replace(view: &mut Gd<Node3D>, mut gun: Gd<Node3D>, id: &StringName) {
    if let Some(mut previous) = node3d(&view.clone().upcast(), "_gun")
        && previous != gun
        && previous.has_meta("zz_supply_follow")
    {
        let callback = previous.get_meta("zz_supply_follow").to::<Callable>();
        if previous.is_connected("visibility_changed", &callback) {
            previous.disconnect("visibility_changed", &callback);
        }
        previous.remove_meta("zz_supply_follow");
    }
    view.set("_gun", &gun.to_variant());
    if !gun.has_meta("zz_supply_follow") {
        let id = view.instance_id();
        let callback = Callable::from_fn("supply_follow", move |_| {
            if let Ok(mut view) = Gd::<Node3D>::try_from_instance_id(id) {
                follow(&mut view);
            }
            Ok(Variant::nil())
        });
        gun.set_meta("zz_supply_follow", &callback.to_variant());
        gun.connect("visibility_changed", &callback);
    }
    item(view, id);
}

pub(super) fn supplies(client: &mut Obj, gun: Gd<Node3D>) {
    let Some(mut slots) = obj(client, "_items") else {
        return;
    };
    let mut view = if let Some(view) = node3d(client, "supply_view") {
        view
    } else {
        let Some(mut camera) = node3d(client, "camera") else {
            return;
        };
        let Some(mut script) = floor::script(client, "ZzSupplyView") else {
            return;
        };
        let Ok(view) = script.call("new", &[]).try_to::<Gd<Node3D>>() else {
            return;
        };
        client.set("supply_view", &view.to_variant());
        camera.add_child(&view);
        let id = view.instance_id();
        slots.connect(
            "held_changed",
            &Callable::from_fn("supply_item", move |args| {
                if let Ok(mut view) = Gd::<Node3D>::try_from_instance_id(id)
                    && let Some(value) = args.first()
                {
                    item(&mut view, &value.to());
                }
                Ok(Variant::nil())
            }),
        );
        view
    };
    replace(&mut view, gun, &slots.get("held").to());
}

fn voice(stream: Option<Gd<AudioStream>>, at: Vector3) -> Gd<AudioStreamPlayer3D> {
    let mut voice = AudioStreamPlayer3D::new_alloc();
    voice.set_stream(stream.as_ref());
    voice.set_position(at);
    voice.set_max_distance(24.);
    voice.set_autoplay(true);
    let finished = voice.callable("queue_free");
    voice.connect("finished", &finished);
    voice
}

fn flame(at: Vector3) -> Gd<Node3D> {
    let mut root = Node3D::new_alloc();
    root.set_name("ZzGrenadeFlame");
    root.set_position(at + Vector3::UP * 0.12);
    let mut skin = paint(Color::from_rgb(1., 0.55, 0.12));
    skin.set_shading_mode(ShadingMode::UNSHADED);
    let mut tongue = CylinderMesh::new_gd();
    tongue.set_top_radius(0.);
    tongue.set_bottom_radius(0.022);
    tongue.set_height(0.09);
    tongue.set_radial_segments(6);
    tongue.set_material(&skin);
    let mut mesh = MeshInstance3D::new_alloc();
    mesh.set_mesh(&tongue);
    root.add_child(&mesh);
    let mut light = OmniLight3D::new_alloc();
    light.set_color(Color::from_rgb(1., 0.6, 0.25));
    light.set_param(godot::classes::light_3d::Param::ENERGY, 0.8);
    light.set_param(godot::classes::light_3d::Param::RANGE, 4.);
    root.add_child(&light);
    root
}

fn sound(holder: &Gd<Node3D>, name: &str) -> Option<Gd<AudioStream>> {
    let path = holder.get_script()?.get_path().to_string();
    let root = path
        .rsplit_once("/game/")
        .map_or("res://", |(root, _)| root);
    godot::tools::try_load(&format!("{root}/sounds/throw/{name}.ogg")).ok()
}

fn pin() -> Option<Gd<AudioStream>> {
    let mut sound =
        godot::tools::try_load::<Script>("res://addons/gs_weapon/core/gs_weapon_sound.gd").ok()?;
    let id = StringName::from("pin_pull");
    let mut counts = sound.get("_counts").to::<VarDictionary>();
    let count = if let Some(value) = counts.get(&id) {
        value.to::<i64>()
    } else {
        let count = (0..16)
            .take_while(|i| {
                ResourceLoader::singleton().exists(&GString::from(&format!(
                    "res://addons/gs_audio/stock/weapons/pin_pull_{i}.ogg"
                )))
            })
            .count() as i64;
        counts.set(&id, count);
        count
    };
    if count <= 0 {
        return None;
    }
    let i = godot::global::randi() as usize % count as usize;
    let path = format!("res://addons/gs_audio/stock/weapons/pin_pull_{i}.ogg");
    if !sound.get("keep_streams").booleanize() {
        return godot::tools::try_load(&path).ok();
    }
    let mut streams = sound.get("_streams").to::<VarDictionary>();
    let mut held = streams
        .get(&id)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    if held.is_empty() {
        held.resize(count as usize, &Variant::nil());
        streams.set(&id, &held);
    }
    if let Some(stream) = held.get(i).and_then(|v| v.try_to().ok()) {
        return Some(stream);
    }
    let stream = godot::tools::try_load::<AudioStream>(&path).ok()?;
    held.set(i, &stream.to_variant());
    Some(stream)
}

fn show(holder: &mut Gd<Node3D>, id: &StringName, on: bool, at: Vector3) {
    if let Some(mut old) = holder.get_node_or_null("ZzGrenadeFlame") {
        holder.remove_child(&old);
        old.queue_free();
    }
    if !on {
        return;
    }
    match id.to_string().as_str() {
        "zz_molotov" => {
            let lighter_strike = voice(sound(holder, "lighter_strike"), at);
            holder.add_child(&lighter_strike);
            holder.add_child(&flame(at));
        }
        "zz_pipe_bomb" => {
            let mut lit = Node3D::new_alloc();
            lit.set_name("ZzGrenadeFlame");
            lit.add_child(&voice(sound(holder, "fuse_burn"), at));
            holder.add_child(&lit);
        }
        _ => holder.add_child(&voice(pin(), at)),
    }
}

fn armed(client: &Obj, session: i64, on: bool) {
    if session != int(client, "_watch_id") {
        let Some(mut other) = pins::player(client, session) else {
            return;
        };
        let id = crate::zz_client_fx::hands_watch::held(&other.clone().upcast());
        show(&mut other, &id, on, Vector3::new(0.3, 1.3, -0.25));
        return;
    }
    let Some(mut camera) = node3d(client, "camera") else {
        return;
    };
    let id = obj(client, "weapons")
        .and_then(|rig| obj(&rig, "arsenal"))
        .and_then(|arsenal| crate::held_slot::current_def(&arsenal).try_to::<Obj>().ok())
        .map_or_else(StringName::default, |def| def.get("id").to());
    show(&mut camera, &id, on, Vector3::new(0.24, -0.16, -0.5));
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn with_supplies(mut client: Obj, gun: Gd<Node3D>) {
        supplies(&mut client, gun)
    }
    #[func]
    fn supply_replace(mut view: Gd<Node3D>, gun: Gd<Node3D>, id: StringName) {
        replace(&mut view, gun, &id)
    }
    #[func]
    fn supply_item(id: StringName, mut view: Gd<Node3D>) {
        item(&mut view, &id)
    }
    #[func]
    fn local_grenade(id: StringName, on: bool, client: Obj) {
        armed(&client, pins::session(&client, &id), on)
    }
    #[func]
    fn grenade_heard(session: i64, on: bool, client: Obj) {
        armed(&client, session, on)
    }
    #[func]
    fn show_grenade(mut holder: Gd<Node3D>, id: StringName, on: bool, at: Vector3) {
        show(&mut holder, &id, on, at)
    }
}
