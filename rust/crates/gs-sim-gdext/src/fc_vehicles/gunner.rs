//! One drawn gunner's hands on a mounted gun: both arms reach for the grips the vehicle's mount names (`grips`: half
//! width, up and back from the pitch node), the waist leaning in when they are too short.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, Skeleton3D};
use godot::prelude::*;

use crate::figure::GSSimFigurePose;
use crate::vehicle_game::num;
use crate::vehicle_match::{dict, node_of, text};

const ARMS: [&str; 6] = [
    "UpperArm.R",
    "LowerArm.R",
    "Middle1.R",
    "UpperArm.L",
    "LowerArm.L",
    "Middle1.L",
];
const WAIST: &str = "Abdomen";
/// Where the elbows point, in the gun's frame: down and out.
const POLE: Vector3 = Vector3::new(0.5, -1.0, 0.0);
/// The most the waist leans, radians.
const LEAN: f64 = 0.8;

pub(super) struct Gunner {
    figure: InstanceId,
    vehicle: i64,
    seat: String,
    /// The node a standing gunner turns with.
    pub(super) ring: Option<Gd<Node3D>>,
    /// What the gun turns on, and its yaw when it points straight out, radians.
    pub(super) swivel: Option<Gd<Node3D>>,
    pub(super) centre: f64,
    pitch: Option<Gd<Node3D>>,
    skeleton: Option<Gd<Skeleton3D>>,
    /// The right grip in the pitch node's frame; the left one mirrors it.
    grip: Vector3,
    arms: PackedInt32Array,
    waist: i32,
    solver: Gd<GSSimFigurePose>,
}

fn mirrored(of: Vector3) -> [Vector3; 2] {
    [of, Vector3::new(-of.x, of.y, of.z)]
}

impl Gunner {
    pub(super) fn new(
        figure: &mut Gd<Object>,
        vehicle: &Gd<Object>,
        id: i64,
        def: &Gd<Object>,
        seat: &Gd<Object>,
        attach: &NodePath,
    ) -> Self {
        let node = node_of(vehicle);
        let at = |path: &NodePath| {
            node.as_ref()
                .and_then(|node| node.try_get_node_as::<Node3D>(path))
        };
        let name = text(seat, "id");
        let mut made = Self {
            figure: figure.instance_id(),
            vehicle: id,
            ring: (!attach.to_string().is_empty())
                .then(|| at(attach))
                .flatten(),
            swivel: None,
            centre: 0.0,
            pitch: None,
            skeleton: None,
            grip: Vector3::ZERO,
            arms: PackedInt32Array::new(),
            waist: -1,
            solver: GSSimFigurePose::new_gd(),
            seat: name,
        };
        let mounts = dict(def, "meta")
            .get("mounts")
            .and_then(|m| m.try_to::<AnyArray>().ok());
        for mount in mounts.iter().flat_map(|m| m.iter_shared()) {
            let Ok(mount) = mount.try_to::<AnyDictionary>() else {
                continue;
            };
            let word = |key: &str| mount.get(key).map(|v| v.to_string()).unwrap_or_default();
            let grips = mount.get("grips").and_then(|g| g.try_to::<AnyArray>().ok());
            let (true, Some(grips)) = (word("seat") == made.seat, grips) else {
                continue;
            };
            let part = |i: usize| grips.get(i).and_then(|v| num(&v)).unwrap_or(0.0) as real;
            made.grip = Vector3::new(part(0), part(1), part(2));
            made.pitch = at(&NodePath::from(&word("pitch_path")));
            if let Some(pitch) = &made.pitch {
                made.swivel = pitch.get_parent().and_then(|p| p.try_cast::<Node3D>().ok());
                made.centre = mount
                    .get("yaw_center_deg")
                    .and_then(|v| num(&v))
                    .unwrap_or(0.0)
                    .to_radians();
            }
        }
        // A handlebar is no gun: it turns nobody round, so there is no swivel.
        let meta = dict(seat, "meta");
        if made.pitch.is_none()
            && let Some(bar) = meta
                .get("grips")
                .and_then(|g| g.try_to::<AnyDictionary>().ok())
        {
            let spot = bar.get("at").and_then(|a| a.try_to::<AnyArray>().ok());
            let part = |i: usize| {
                spot.as_ref()
                    .and_then(|a| a.get(i))
                    .and_then(|v| num(&v))
                    .unwrap_or(0.0) as real
            };
            made.grip = Vector3::new(part(0), part(1), part(2));
            let path = bar.get("path").map(|p| p.to_string()).unwrap_or_default();
            made.pitch = at(&NodePath::from(&path));
        }
        if made.pitch.is_none() {
            return made;
        }
        let Ok(Some(skeleton)) = figure
            .call("skeleton", &[])
            .try_to::<Option<Gd<Skeleton3D>>>()
        else {
            return made;
        };
        made.arms = ARMS.iter().map(|bone| skeleton.find_bone(*bone)).collect();
        if !made.arms.contains(-1) {
            made.waist = skeleton.find_bone(WAIST);
            made.skeleton = Some(skeleton);
        }
        made
    }

    /// Whether this still belongs to the same body in the same seat.
    pub(super) fn fits(&self, figure: &Gd<Object>, vehicle: i64, seat: &str) -> bool {
        figure.instance_id() == self.figure && vehicle == self.vehicle && seat == self.seat
    }

    /// Where the right and the left grip are in the world, empty for a mount without any.
    pub(super) fn grips(&self) -> PackedVector3Array {
        match &self.pitch {
            Some(pitch) if pitch.is_instance_valid() => {
                let at = pitch.get_global_transform();
                mirrored(self.grip).iter().map(|&grip| at * grip).collect()
            }
            _ => PackedVector3Array::new(),
        }
    }

    pub(super) fn arms(&self) -> PackedInt32Array {
        self.arms.clone()
    }

    /// Leans the waist and turns both arms so the hands are on the grips.
    pub(super) fn hold(&mut self) {
        let (Some(skeleton), Some(pitch)) = (&self.skeleton, &self.pitch) else {
            return;
        };
        if !skeleton.is_instance_valid() || !pitch.is_instance_valid() {
            return;
        }
        let into = skeleton.get_global_transform().affine_inverse() * pitch.get_global_transform();
        let targets = mirrored(self.grip)
            .iter()
            .map(|&grip| into * grip)
            .collect();
        let poles = mirrored(POLE)
            .iter()
            .map(|&pole| into.basis * pole)
            .collect();
        self.solver.bind_mut().brace(
            Some(skeleton.clone()),
            self.waist,
            self.arms.clone(),
            targets,
            poles,
            LEAN,
        );
    }
}
