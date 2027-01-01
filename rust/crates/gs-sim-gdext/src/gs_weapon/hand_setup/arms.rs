//! First-person arm construction and the stock fallback hand.
use super::{GSSimRigHooks, Model, Obj, arm_pose, hand_model};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{
    ArrayMesh, BaseMaterial3D, BoxMesh, CylinderMesh, Mesh, MeshInstance3D, Script,
    StandardMaterial3D, SurfaceTool, Texture2D, mesh::PrimitiveType,
};
use godot::prelude::*;
use std::cell::RefCell;

const ARENA: &str = "res://addons/fc_weapons/view/aw_view_arms.gd";
const ZOMBIE: &str = "res://addons/zee_weapons/view/zee_view_arms.gd";
const RIGGED: &str = "res://assets/arms/arms-rigged.glb";
const HOOKS: &[&str] = &[
    "build",
    "_build_rigged",
    "_build_glove_arm",
    "_find_named",
    "_apply_skin",
    "_set_on_top",
];

static AW: Stock = Stock::new("aw_view_arms.gd", HOOKS);
static ZEE: Stock = Stock::new("zee_view_arms.gd", HOOKS);
static PROVIDER: Stock = Stock::new(
    "zee_art_provider.gd",
    &["rigged_arms_model", "model_exists"],
);

fn hooks(zee: bool) -> &'static Stock {
    if zee { &ZEE } else { &AW }
}

pub(super) fn attach(view: &mut Obj, zee: bool) {
    let provided = obj(view, "arms_ref").and_then(|mut reference| {
        let answer = reference
            .call("resolve", vslice![*view])
            .try_to::<Obj>()
            .ok()?;
        let arms = obj(&answer, "value")?;
        (answer.get("ok").booleanize() && hooks(zee).extends(&arms)).then_some(arms)
    });
    let mut arms = if let Some(arms) = provided {
        if !zee {
            let grip = arms.get_property_list().iter_shared().any(|prop| {
                prop.get("name")
                    .is_some_and(|name| name.to_string() == "cycle_grip")
            });
            view.set("_arms_cycle_grip", &grip.to_variant());
        }
        arms
    } else {
        let path = if zee { ZOMBIE } else { ARENA };
        let Ok(mut script) = godot::tools::try_load::<Script>(path) else {
            return;
        };
        let Ok(mut arms) = script.call("new", &[]).try_to::<Model>() else {
            return;
        };
        let Ok(mut animated) = view.get("_animated").try_to::<Model>() else {
            arms.free();
            return;
        };
        arms.set("view_layer", &view.get("view_layer"));
        arms.set_name("Arms");
        arms.set("skin", &view.get("arm_skin"));
        animated.add_child(&arms);
        arms.upcast()
    };
    view.set("_arms", &arms.to_variant());
    if hooks(zee).own(&arms) & 1 != 0 {
        arms.call("build", &[]);
    } else {
        build(&mut arms, zee);
    }
}

fn arm_model(arms: &Obj, path: &Variant, zee: bool) -> Option<Model> {
    if zee {
        hand_model::zee_model(arms, path)
    } else {
        super::aw_build::cache(path)
    }
}

fn rigged(arms: &mut Obj, zee: bool) -> bool {
    let mut path = GString::from(RIGGED);
    if zee && let Some(mut provider) = obj(arms, "art_provider") {
        let own = PROVIDER.own(&provider);
        if own & 1 != 0 || !PROVIDER.extends(&provider) {
            path = provider.call("rigged_arms_model", &[]).to();
        }
        if own & 2 != 0 && !provider.call("model_exists", vslice![path]).booleanize() {
            return false;
        }
    }
    let class = if zee {
        "res://addons/zee_weapons/view/zee_rigged_arm.gd"
    } else {
        "res://addons/fc_weapons/view/aw_rigged_arm.gd"
    };
    let Ok(mut script) = godot::tools::try_load::<Script>(class) else {
        return false;
    };
    let Ok(mut root) = arms.clone().try_cast::<Node3D>() else {
        return false;
    };
    let mut parts = Vec::new();
    for name in ["arm-right", "arm-left"] {
        let Some(mut model) = arm_model(arms, &path.to_variant(), zee) else {
            return false;
        };
        let Ok(mut part) = script.call("new", &[]).try_to::<Model>() else {
            model.queue_free();
            return false;
        };
        part.set_name(name);
        part.set("detail", &arms.get("arm_detail"));
        root.add_child(&part);
        let glove = arms.get("glove_color").to::<Color>();
        let sleeve = arms.get("sleeve_color").to::<Color>();
        let layer = arms.get("view_layer").to::<i64>();
        if !super::rigged::setup(&mut part, model.clone(), glove, sleeve, layer, zee) {
            part.queue_free();
            model.queue_free();
            return false;
        }
        parts.push(part);
    }
    arms.set("_right", &parts[0].to_variant());
    arms.set("_left", &parts[1].to_variant());
    true
}

fn build(arms: &mut Obj, zee: bool) -> bool {
    if arms.get("_built").booleanize() {
        return true;
    }
    let own = hooks(zee).own(arms);
    let mut style = arms.get("style").to::<StringName>();
    arms.set("_style_built", &style.to_variant());
    if style == "rigged" {
        let done = if own & 2 != 0 {
            arms.call("_build_rigged", &[]).booleanize()
        } else {
            rigged(arms, zee)
        };
        if !done {
            style = StringName::from("gloves");
            arms.set("_style_built", &style.to_variant());
        }
    }
    if style == "gloves" {
        for (name, field) in [("arm-right", "_right"), ("arm-left", "_left")] {
            let part = if own & 4 != 0 {
                arms.call("_build_glove_arm", vslice![name]).try_to().ok()
            } else {
                glove(arms, name)
            };
            arms.set(field, &part.to_variant());
        }
    } else if style != "rigged" {
        let Some(mut model) = arm_model(arms, &arms.get("model_path"), zee) else {
            return false;
        };
        let Ok(mut parent) = arms.clone().try_cast::<Node>() else {
            return false;
        };
        for (name, field) in [("arm-left", "_left"), ("arm-right", "_right")] {
            let part = if own & 8 != 0 {
                arms.call("_find_named", vslice![model, name])
                    .try_to()
                    .ok()
            } else {
                find(&model.clone().upcast(), name)
            };
            if let Some(mut node) = part.clone()
                && let Some(mut old) = node.get_parent()
            {
                old.remove_child(&node);
                node.set("owner", &Variant::nil());
                parent.add_child(&node);
            }
            arms.set(field, &part.to_variant());
        }
        model.queue_free();
        if !arms.get("skin").to::<GString>().is_empty() {
            if own & 16 != 0 {
                arms.call("_apply_skin", vslice![parent]);
            } else {
                skin(arms, &parent);
            }
        }
    }
    if style != "rigged" {
        let Ok(root) = arms.clone().try_cast::<Node>() else {
            return false;
        };
        if own & 32 != 0 {
            arms.call("_set_on_top", vslice![root]);
        } else {
            top(arms, &root);
        }
    }
    arms.set("_built", &true.to_variant());
    let pose = arms.get("_pose").to();
    arm_pose(arms, pose, zee, false);
    true
}

fn find(root: &Gd<Node>, name: &str) -> Option<Model> {
    if root.get_name() == name {
        return root.clone().try_cast().ok();
    }
    root.find_child_ex(name)
        .owned(false)
        .done()?
        .try_cast()
        .ok()
}

fn meshes(root: &Gd<Node>) -> impl Iterator<Item = Gd<MeshInstance3D>> {
    let parts = root
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done();
    parts
        .iter_shared()
        .filter_map(|node| node.try_cast().ok())
        .collect::<Vec<_>>()
        .into_iter()
}

fn skin(arms: &Obj, root: &Gd<Node>) {
    let path = arms.get("skin").to::<GString>();
    let Ok(texture) = godot::tools::try_load::<Texture2D>(&path) else {
        return;
    };
    for mut mesh in meshes(root) {
        let mut material = StandardMaterial3D::new_gd();
        material.set("albedo_texture", &texture.to_variant());
        material.set("texture_filter", &0i64.to_variant());
        mesh.set_material_override(&material);
    }
}

fn top(arms: &Obj, root: &Gd<Node>) {
    let layer = arms.get("view_layer").to::<i64>();
    for mut mesh in meshes(root) {
        mesh.set("sorting_offset", &100.0f64.to_variant());
        mesh.set("cast_shadow", &0i64.to_variant());
        let material = mesh.get_material_override().unwrap_or_else(|| {
            let mat = mesh
                .get_active_material(0)
                .and_then(|source| source.try_cast::<StandardMaterial3D>().ok())
                .and_then(|source| source.duplicate_resource_ex().done_or_null())
                .and_then(|copy| copy.try_cast::<StandardMaterial3D>().ok())
                .unwrap_or_else(StandardMaterial3D::new_gd);
            mesh.set_material_override(&mat);
            mat.upcast()
        });
        if let Ok(mut base) = material.try_cast::<BaseMaterial3D>() {
            base.set("disable_receive_shadows", &true.to_variant());
        }
        if layer > 0 {
            mesh.set_layer_mask(1 << (layer - 1));
        }
    }
}

thread_local! {
    static FIST: RefCell<Option<Gd<ArrayMesh>>> = const { RefCell::new(None) };
}

fn fist() -> Option<Gd<ArrayMesh>> {
    if let Some(mesh) = FIST.with_borrow(|mesh| mesh.clone()) {
        return Some(mesh);
    }
    let mut tool = SurfaceTool::new_gd();
    tool.begin(PrimitiveType::TRIANGLES);
    let mut add = |size: Vector3, at: Vector3, angle: f32| {
        let mut cube = BoxMesh::new_gd();
        cube.set_size(size);
        let basis = Basis::from_axis_angle(Vector3::UP, angle.to_radians());
        tool.append_from(&cube, 0, Transform3D::new(basis, at));
    };
    let radius = 0.017;
    add(
        Vector3::new(radius * 1.6, 0.078, radius * 1.6),
        Vector3::ZERO,
        0.,
    );
    add(
        Vector3::new(0.026, 0.084, 0.085),
        Vector3::new(radius + 0.016, 0., 0.03),
        0.,
    );
    add(
        Vector3::new(0.03, 0.07, 0.04),
        Vector3::new(radius * 0.4, -0.004, radius + 0.026),
        0.,
    );
    let on_ring = |angle: f32, y: f32| {
        let (sin, cos) = angle.to_radians().sin_cos();
        Vector3::new(cos * (radius + 0.012), y, -sin * (radius + 0.012))
    };
    for (angle, width) in [
        (20., 0.04),
        (62., 0.04),
        (104., 0.04),
        (146., 0.038),
        (186., 0.03),
    ] {
        add(Vector3::new(0.022, 0.08, width), on_ring(angle, 0.), angle);
    }
    add(
        Vector3::new(0.016, 0.086, 0.02),
        Vector3::new(radius + 0.03, 0., -0.006),
        0.,
    );
    for (angle, width) in [(-40., 0.036), (-90., 0.036), (-140., 0.03)] {
        add(
            Vector3::new(0.021, 0.022, width),
            on_ring(angle, 0.028),
            angle,
        );
    }
    tool.generate_normals();
    let mesh = tool.commit()?;
    FIST.with_borrow_mut(|slot| *slot = Some(mesh.clone()));
    Some(mesh)
}

fn flat(colour: Color, roughness: f64) -> Gd<StandardMaterial3D> {
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(colour);
    material.set_roughness(roughness as f32);
    material
}

fn tube(bottom: f32) -> Gd<Mesh> {
    let mut tube = CylinderMesh::new_gd();
    tube.set_radial_segments(6);
    tube.set_rings(1);
    tube.set_height(1.);
    tube.set_top_radius(0.5);
    tube.set_bottom_radius(bottom);
    tube.upcast()
}

fn glove(arms: &Obj, name: &str) -> Option<Model> {
    let mut root = arms.clone().try_cast::<Node3D>().ok()?;
    let mut arm = Node3D::new_alloc();
    arm.set_name(name);
    root.add_child(&arm);
    let hand = arms.get("glove_color").to::<Color>();
    let sleeve = arms.get("sleeve_color").to::<Color>();
    for (name, mesh, colour, roughness) in [
        ("Hand", fist().map(Gd::upcast), hand, 0.85),
        ("Sleeve", Some(tube(0.46)), sleeve, 0.9),
        ("Cuff", Some(tube(0.5)), hand.lightened(0.12), 0.85),
    ] {
        let mut part = MeshInstance3D::new_alloc();
        part.set_name(name);
        part.set_mesh(mesh.as_ref());
        part.set_material_override(&flat(colour, roughness));
        arm.add_child(&part);
    }
    Some(arm)
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn hand_arms(mut view: Obj, zee: bool) {
        attach(&mut view, zee);
    }

    #[func]
    fn arm_build(mut arms: Obj, zee: bool) -> bool {
        build(&mut arms, zee)
    }

    #[func]
    fn arm_rigged(mut arms: Obj, zee: bool) -> bool {
        rigged(&mut arms, zee)
    }

    #[func]
    fn arm_part(root: Gd<Node>, wanted: GString) -> Option<Model> {
        find(&root, &wanted.to_string())
    }

    #[func]
    fn arm_skin(arms: Obj, root: Gd<Node>) {
        skin(&arms, &root);
    }

    #[func]
    fn arm_top(arms: Obj, root: Gd<Node>) {
        top(&arms, &root);
    }

    #[func]
    fn glove_arm(arms: Obj, name: GString) -> Option<Model> {
        glove(&arms, &name.to_string())
    }

    #[func]
    fn glove_mesh() -> Option<Gd<ArrayMesh>> {
        fist()
    }

    #[func]
    fn glove_flat(colour: Color, roughness: f64) -> Gd<StandardMaterial3D> {
        flat(colour, roughness)
    }
}
