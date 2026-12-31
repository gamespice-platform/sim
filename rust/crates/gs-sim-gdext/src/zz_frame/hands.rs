use super::{GSSimZzFrame, Node3D, Time, floor};
use crate::stock::Stock;
use godot::classes::{BoxMesh, MeshInstance3D, PackedScene, Script};
use godot::prelude::*;

static DEFIB: Stock = Stock::new("zz_defib_hands.gd", &["present"]);
static BOX: Stock = Stock::new("zz_box_hands.gd", &["present"]);
static ARMS: Stock = Stock::new("zee_view_arms.gd", &["reach"]);

pub(super) fn defib(hands: &mut Gd<Node3D>, out: bool, charge: f64, delta: f64) {
    if !DEFIB.extends(hands) || DEFIB.own(hands) != 0 {
        hands.call("present", vslice![out, charge, delta]);
        return;
    }
    present_defib(hands, out, charge, delta);
}

fn present_defib(hands: &mut Gd<Node3D>, out: bool, charge: f64, delta: f64) {
    hands.set_visible(out);
    if !out {
        hands.set("_raise", &0.0f64.to_variant());
        return;
    }
    if hands.get("_model").is_nil() {
        build_defib(hands);
    }
    let Ok(mut model) = hands.get("_model").try_to::<Gd<Node3D>>() else {
        return;
    };
    let raised = (hands.get("_raise").to::<f64>() + delta / 0.25).min(1.);
    hands.set("_raise", &raised.to_variant());
    let rise = raised * raised * (3. - 2. * raised);
    let shake = (charge * 0.006 * (Time::singleton().get_ticks_msec() as f64 * 0.06).sin()) as f32;
    let position = Vector3::new(shake, -0.34 - 0.4 * (1. - rise) as f32 + shake, -0.55);
    model.set_position(position);
    model.set_rotation_degrees(Vector3::new(-18., 180., 0.));
    let Ok(mut arms) = hands.get("_arms").try_to::<Gd<Node3D>>() else {
        return;
    };
    let basis = model.get_basis();
    let right = position + basis * Vector3::new(0.17, 0.08, 0.);
    let left = position + basis * Vector3::new(-0.17, 0.08, 0.);
    let pose = StringName::from("rifle");
    #[cfg(feature = "world_hold")]
    if ARMS.extends(&arms) && ARMS.own(&arms) == 0 {
        crate::zee_weapons::arms::GSSimZeeArms::reach(
            arms,
            right,
            left,
            pose,
            Vector3::UP,
            Vector3::UP,
            0.04,
        );
        return;
    }
    arms.call(
        "reach",
        vslice![right, left, pose, Vector3::UP, Vector3::UP, 0.04f64],
    );
}

pub(super) fn crate_pose(
    hands: &mut Gd<Node3D>,
    out: bool,
    use_part: f64,
    colour: Variant,
    delta: f64,
) {
    if !BOX.extends(hands) || BOX.own(hands) != 0 {
        hands.call("present", vslice![out, use_part, colour, delta]);
        return;
    }
    if out
        && (hands.get("_crate").to::<VarDictionary>().is_empty() || hands.get("_colour") != colour)
    {
        rebuild(hands, colour.to());
    }
    if let Ok(mut pose) = hands
        .get("_pose")
        .try_to::<Gd<crate::zz_client_fx::box_hands::GSSimZzBoxHands>>()
    {
        pose.bind_mut().present(hands.clone(), out, use_part, delta);
    }
}

fn arms(hands: &mut Gd<Node3D>) -> Option<Gd<Node3D>> {
    let mut script =
        godot::tools::try_load::<Script>("res://addons/zee_weapons/view/zee_view_arms.gd").ok()?;
    let mut arms = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
    arms.set("view_layer", &0i64.to_variant());
    hands.add_child(&arms);
    if !arms
        .call("build", &[])
        .try_to::<Gd<Object>>()
        .is_ok_and(|result| result.get("ok").booleanize())
    {
        arms.queue_free();
        hands.set("_arms", &Variant::nil());
        return None;
    }
    hands.set("_arms", &arms.to_variant());
    Some(arms)
}

fn model(hands: &Gd<Node3D>) -> Option<Gd<Node3D>> {
    let source = hands.get_script()?.get_path().to_string();
    let root = source.rsplit_once("/game/")?.0;
    let path = format!("{root}/assets/defib/defib.glb");
    godot::tools::try_load::<PackedScene>(&path)
        .ok()?
        .instantiate()?
        .try_cast()
        .ok()
}

fn build_defib(hands: &mut Gd<Node3D>) {
    let model = model(hands).unwrap_or_else(|| {
        let mut node = Node3D::new_alloc();
        let mut mesh = BoxMesh::new_gd();
        mesh.set_size(Vector3::new(0.3, 0.16, 0.4));
        let mut part = MeshInstance3D::new_alloc();
        part.set_mesh(&mesh);
        part.set_position(Vector3::UP * 0.08);
        node.add_child(&part);
        node
    });
    hands.set("_model", &model.to_variant());
    hands.add_child(&model);
    arms(hands);
}

fn part(model: &mut Gd<Node3D>, name: &str) -> Gd<Node3D> {
    model
        .find_child_ex(name)
        .owned(false)
        .done()
        .and_then(|child| child.try_cast().ok())
        .unwrap_or_else(|| {
            let part = Node3D::new_alloc();
            model.add_child(&part);
            part
        })
}

fn rebuild(hands: &mut Gd<Node3D>, colour: Color) {
    for mut child in hands.get_children().iter_shared() {
        child.queue_free();
    }
    let mut chest = floor::chest_model(&hands.clone().upcast(), colour);
    let lid = part(&mut chest, "Lid");
    let mut glow = part(&mut chest, "Glow");
    glow.set_visible(false);
    chest.set_scale(Vector3::ONE * (0.4 / 0.592));
    chest.set_position(Vector3::DOWN * 0.11);
    let mut root = Node3D::new_alloc();
    root.set_name("Crate");
    root.add_child(&chest);
    hands.set("_colour", &colour.to_variant());
    hands.set(
        "_crate",
        &vdict! {"root"=>&root,"lid"=>&lid,"glow"=>&glow}.to_variant(),
    );
    hands.add_child(&root);
    let mut arms = arms(hands);
    if let Some(arm) = arms.as_mut() {
        let grip = StringName::from("rifle");
        #[cfg(feature = "world_hold")]
        if ARMS.extends(arm) && ARMS.own(arm) == 0 {
            crate::zee_weapons::arms::GSSimZeeArms::reach(
                arm.clone(),
                Vector3::ZERO,
                Vector3::ZERO,
                grip,
                Vector3::UP,
                Vector3::UP,
                0.04,
            );
        } else {
            arm.call(
                "reach",
                vslice![
                    Vector3::ZERO,
                    Vector3::ZERO,
                    grip,
                    Vector3::UP,
                    Vector3::UP,
                    0.04
                ],
            );
        }
        #[cfg(not(feature = "world_hold"))]
        arm.call(
            "reach",
            vslice![
                Vector3::ZERO,
                Vector3::ZERO,
                grip,
                Vector3::UP,
                Vector3::UP,
                0.04
            ],
        );
    }
    if let Ok(mut pose) = hands
        .get("_pose")
        .try_to::<Gd<crate::zz_client_fx::box_hands::GSSimZzBoxHands>>()
    {
        pose.bind_mut().hold(root, lid, glow, arms, 0.2);
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn present_box(mut hands: Gd<Node3D>, out: bool, deploying: f64, colour: Color, delta: f64) {
        if out
            && (hands.get("_crate").to::<VarDictionary>().is_empty()
                || hands.get("_colour") != colour.to_variant())
        {
            rebuild(&mut hands, colour);
        }
        if let Ok(mut pose) = hands
            .get("_pose")
            .try_to::<Gd<crate::zz_client_fx::box_hands::GSSimZzBoxHands>>()
        {
            pose.bind_mut().present(hands, out, deploying, delta);
        }
    }
    #[func]
    fn present_defib(mut hands: Gd<Node3D>, out: bool, charge: f64, delta: f64) {
        present_defib(&mut hands, out, charge, delta);
    }
}
