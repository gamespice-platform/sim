//! `GSSimRopeView`: a rope between two bodies, or a body and a point, drawn as a sagging line. It follows its ends by
//! itself: a script or a mirror says once what it hangs between, and it redraws only when an end has moved.

use std::f32::consts::PI;

use godot::classes::base_material_3d::ShadingMode;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::PrimitiveType;
use godot::classes::{IMeshInstance3D, ImmediateMesh, MeshInstance3D, StandardMaterial3D};
use godot::prelude::*;

/// Slack under this draws straight.
const TAUT: f32 = 0.05;
const SEGMENTS: u8 = 8;
/// How far the middle hangs for each metre of slack.
const SAG: f32 = 0.5;

/// What a rope's far end is on.
#[derive(Default)]
enum End {
    #[default]
    Nothing,
    Point(Vector3),
    Node(Gd<Node3D>, Vector3),
}

/// What a mirror was told a rope is: the peer's net id (0 a world point), both anchors and the length.
pub(crate) type Told = (i64, Vector3, Vector3, f64);

#[derive(GodotClass)]
#[class(base = MeshInstance3D, init)]
pub struct GSSimRopeView {
    /// Whether anything has been drawn.
    #[var(no_set)]
    drawn: bool,
    from: Option<Gd<Node3D>>,
    from_local: Vector3,
    to: End,
    length: f64,
    /// The two ends as last drawn.
    last: Option<(Vector3, Vector3)>,
    lines: Option<Gd<ImmediateMesh>>,
    /// For the mirrors: what the rope was last made from.
    pub(crate) told: Option<Told>,
    base: Base<MeshInstance3D>,
}

#[godot_api]
impl IMeshInstance3D for GSSimRopeView {
    fn ready(&mut self) {
        let mut paint = StandardMaterial3D::new_gd();
        paint.set_shading_mode(ShadingMode::UNSHADED);
        paint.set_albedo(Color::from_rgb(0.85, 0.80, 0.62));
        let lines = self.lines();
        let mut me = self.base_mut();
        me.set_as_top_level(true);
        me.set_global_transform(Transform3D::IDENTITY);
        me.set_mesh(&lines);
        me.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        me.set_material_override(&paint);
    }

    fn process(&mut self, _delta: f64) {
        let Some(ends) = self.ends() else {
            return;
        };
        if self.last != Some(ends) {
            self.line(ends);
        }
    }
}

#[godot_api]
impl GSSimRopeView {
    /// Hangs it from `from` to `peer`, each at a point of its own; without a peer it keeps what it drew.
    #[func]
    pub(crate) fn follow(
        &mut self,
        from: Gd<Node3D>,
        from_local: Vector3,
        peer: Option<Gd<Node3D>>,
        peer_local: Vector3,
        length: f64,
    ) {
        crate::calls::hit("GSSimRopeView.follow");
        self.to = peer.map_or(End::Nothing, |node| End::Node(node, peer_local));
        self.tie(from, from_local, length);
    }

    /// Hangs it from `from` to a point of the world.
    #[func]
    pub(crate) fn hang(
        &mut self,
        from: Gd<Node3D>,
        from_local: Vector3,
        point: Vector3,
        length: f64,
    ) {
        crate::calls::hit("GSSimRopeView.hang");
        self.to = End::Point(point);
        self.tie(from, from_local, length);
    }
}

impl GSSimRopeView {
    fn tie(&mut self, from: Gd<Node3D>, from_local: Vector3, length: f64) {
        self.from = Some(from);
        self.from_local = from_local;
        self.length = length;
        self.last = None;
    }

    fn lines(&mut self) -> Gd<ImmediateMesh> {
        self.lines
            .get_or_insert_with(ImmediateMesh::new_gd)
            .clone()
    }

    /// Both ends in the world; `None` while either has gone.
    fn ends(&self) -> Option<(Vector3, Vector3)> {
        let from = self.from.as_ref().and_then(live)?;
        let far = match &self.to {
            End::Nothing => return None,
            End::Point(at) => *at,
            End::Node(node, local) => live(node)?.get_global_transform() * *local,
        };
        Some((from.get_global_transform() * self.from_local, far))
    }

    #[allow(clippy::cast_possible_truncation)] // a vertex holds f32
    fn line(&mut self, (a, b): (Vector3, Vector3)) {
        let mut lines = self.lines();
        let slack = (self.length as f32 - a.distance_to(b)).max(0.0);
        let segments = if slack > TAUT { SEGMENTS } else { 1 };
        lines.clear_surfaces();
        lines.surface_begin(PrimitiveType::LINE_STRIP);
        for i in 0..=segments {
            let t = f32::from(i) / f32::from(segments);
            let mut point = a.lerp(b, t);
            point.y -= (t * PI).sin() * slack * SAG;
            lines.surface_add_vertex(point);
        }
        lines.surface_end();
        self.last = Some((a, b));
        self.drawn = true;
    }
}

fn live(node: &Gd<Node3D>) -> Option<&Gd<Node3D>> {
    (node.is_instance_valid() && node.is_inside_tree()).then_some(node)
}
