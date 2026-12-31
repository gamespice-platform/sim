//! Draw the sockets, hand targets and bone axes for the optional pose overlay.
use super::{GSSimViewArms, LEFT_REST, Tick};
use godot::classes::{
    ImmediateMesh, MeshInstance3D, Node3D, Script, Skeleton3D, mesh::PrimitiveType,
};
use godot::prelude::*;
type Rig = Gd<Node3D>;
const BONES: [&str; 6] = [
    "UpperArm.R",
    "LowerArm.R",
    "Middle1.R",
    "UpperArm.L",
    "LowerArm.L",
    "Middle1.L",
];

fn line(mesh: &mut Gd<ImmediateMesh>, from: Vector3, to: Vector3, color: Color) {
    mesh.surface_set_color(color);
    mesh.surface_add_vertex(from);
    mesh.surface_add_vertex(to);
}
fn cross(mesh: &mut Gd<ImmediateMesh>, at: Vector3, size: f32, color: Color) {
    for axis in [Vector3::RIGHT, Vector3::UP, Vector3::BACK] {
        let extent = axis * size * 0.5;
        line(mesh, at - extent, at + extent, color);
    }
}
fn render(debug: &mut Gd<MeshInstance3D>, sk: &Gd<Skeleton3D>, pairs: &[(Vector3, Vector3, &str)]) {
    let Ok(mut mesh) = debug.get("_mesh").try_to::<Gd<ImmediateMesh>>() else {
        return;
    };
    let size = debug.get("size").to::<f32>();
    let tolerance = debug.get("tolerance").to::<f32>();
    debug.set_global_transform(Transform3D::IDENTITY);
    mesh.clear_surfaces();
    mesh.surface_begin(PrimitiveType::LINES);
    let world = sk.get_global_transform();
    for &(socket, target, bone) in pairs {
        cross(&mut mesh, socket, size, Color::YELLOW);
        cross(&mut mesh, target, size, Color::CYAN);
        let id = sk.find_bone(bone);
        if id >= 0 {
            let hand = world * sk.get_bone_global_pose(id).origin;
            let color = if hand.distance_to(target) > tolerance {
                Color::RED
            } else {
                Color::GREEN
            };
            line(&mut mesh, target, hand, color);
        }
    }
    for bone in BONES {
        let id = sk.find_bone(bone);
        if id < 0 {
            continue;
        }
        let pose = world * sk.get_bone_global_pose(id);
        for (axis, color) in [
            (pose.basis.col_a(), Color::RED),
            (pose.basis.col_b(), Color::GREEN),
            (pose.basis.col_c(), Color::BLUE),
        ] {
            line(
                &mut mesh,
                pose.origin,
                pose.origin + axis.normalized_or_zero() * size,
                color,
            );
        }
    }
    mesh.surface_end();
}

pub(super) fn draw(
    tick: &mut Tick,
    sk: &Gd<Skeleton3D>,
    figure: &Rig,
    right: Vector3,
    two: bool,
    left_on: bool,
) {
    let Some(grip) = tick.grip.as_ref() else {
        return;
    };
    let mut debug = if let Ok(debug) = tick.node.get("_pose_debug").try_to::<Gd<MeshInstance3D>>() {
        debug
    } else {
        let Ok(mut class) =
            try_load::<Script>("res://addons/gs_player_char/nodes/gs_view_arms_pose_debug.gd")
        else {
            return;
        };
        let Ok(debug) = class.call("new", &[]).try_to::<Gd<MeshInstance3D>>() else {
            return;
        };
        tick.node.add_child(&debug);
        tick.node.set("_pose_debug", &debug.to_variant());
        debug
    };
    let mut pairs = [(grip.grip_world(), right, "Middle1.R"); 2];
    if left_on {
        let from = if two {
            grip.support_world()
        } else {
            figure.get_global_transform() * (tick.vec(&tick.k.base) + LEFT_REST)
        };
        pairs[1] = (from, tick.vec(&tick.k.pass_left), "Middle1.L");
    }
    render(&mut debug, sk, &pairs[..if left_on { 2 } else { 1 }]);
}

#[godot_api(secondary)]
impl GSSimViewArms {
    #[func]
    fn debug_pose(mut debug: Gd<MeshInstance3D>, sk: Gd<Skeleton3D>, pairs: VarArray) {
        let rows: Vec<_> = pairs
            .iter_shared()
            .filter_map(|row| row.try_to::<VarArray>().ok())
            .collect();
        let names: Vec<_> = rows
            .iter()
            .map(|row| row.at(2).stringify().to_string())
            .collect();
        let data: Vec<_> = rows
            .iter()
            .zip(&names)
            .map(|(row, name)| (row.at(0).to(), row.at(1).to(), name.as_str()))
            .collect();
        render(&mut debug, &sk, &data);
    }
}
