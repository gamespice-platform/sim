//! A course asked every tick (`gs_sim_course`). `GSSimZones` and `GSSimCourseLegs`: its turned boxes for every runner of
//! a tick in one call, and which hop or ladder a bot's path takes from where it stands. `GSSimCourseDeck`: where its
//! moving pieces and tiles are, what they hold up and carry. `GSSimCourseWalk`: a bot's next path point, the teleport it
//! walks into and the boxes that hurt ahead. Each is written when the course or the path changes.

use crate::course_nodes::Nodes;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_course::{Deck, Kind, LegSet, Pace, Reach, Tiles, Walk, Zone, ZoneSet};
use gs_sim_math::{Vec3, Xform};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn list(points: &PackedVector3Array) -> Vec<Vec3> {
    points.as_slice().iter().map(|p| v3(*p)).collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZones {
    pub(crate) set: ZoneSet,
}

#[godot_api]
impl GSSimZones {
    /// Forgets every zone and lift (a new course).
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimZones.clear");
        self.set.clear();
    }

    /// Adds to [param group] the box that holds a point when `inverse * (point - at)` is within
    /// [param bounds]: low x, y, z, then high x, y, z. False, adding nothing, when it is not six numbers or
    /// the group is out of range.
    #[func]
    fn add_zone(
        &mut self,
        group: i64,
        inverse: Basis,
        at: Vector3,
        bounds: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimZones.add_zone");
        let &[lx, ly, lz, hx, hy, hz] = bounds.as_slice() else {
            return false;
        };
        self.set.add(
            group,
            Zone {
                inverse: inverse.rows.map(v3),
                at: v3(at),
                low: [lx, ly, lz],
                high: [hx, hy, hz],
            },
        )
    }

    /// What is added to a point before [param group] is asked: a runner's middle over its feet.
    #[func]
    fn set_lift(&mut self, group: i64, lift: Vector3) -> bool {
        crate::calls::hit("GSSimZones.set_lift");
        self.set.set_lift(group, v3(lift))
    }

    #[func]
    fn count(&self, group: i64) -> i64 {
        crate::calls::hit("GSSimZones.count");
        self.set.count(group) as i64
    }

    /// The first zone of each group holding each point, or -1: `groups.size()` answers a point, in order.
    #[func]
    fn first_in(&self, points: PackedVector3Array, groups: PackedInt32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimZones.first_in");
        let out = self.set.first_in(&list(&points), groups.as_slice());
        PackedInt32Array::from(out.as_slice())
    }

    /// The first zone of [param group] holding [param point], or -1.
    #[func]
    fn first_at(&self, group: i32, point: Vector3) -> i64 {
        crate::calls::hit("GSSimZones.first_at");
        let out = self.set.first_in(
            &list(&PackedVector3Array::from([point].as_slice())),
            &[group],
        );
        out.first().map_or(-1, |zone| i64::from(*zone))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseLegs {
    set: LegSet,
}

#[godot_api]
impl GSSimCourseLegs {
    /// Forgets every leg.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimCourseLegs.clear");
        self.set.clear();
    }

    /// Replaces the legs of [param group]: where each starts and ends. False, changing nothing, for lists of
    /// two lengths or a group out of range.
    #[func]
    fn set_legs(&mut self, group: i64, from: PackedVector3Array, to: PackedVector3Array) -> bool {
        crate::calls::hit("GSSimCourseLegs.set_legs");
        self.set.set(group, &list(&from), &list(&to))
    }

    #[func]
    fn count(&self, group: i64) -> i64 {
        crate::calls::hit("GSSimCourseLegs.count");
        self.set.count(group) as i64
    }

    /// The first leg of [param group], from index [param since] on, that starts nearer than
    /// the first of [param reach] flat to [param feet] and ends nearer than the second flat to a point of [param path], both
    /// within the third in height; or -1.
    #[func]
    fn leg_at(
        &self,
        group: i64,
        feet: Vector3,
        path: PackedVector3Array,
        reach: PackedFloat64Array,
        since: i64,
    ) -> i64 {
        crate::calls::hit("GSSimCourseLegs.leg_at");
        let &[start, end, height] = reach.as_slice() else {
            return -1;
        };
        let reach = Reach { start, end, height };
        i64::from(self.set.leg_at(group, v3(feet), &list(&path), reach, since))
    }
}

fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// A row of numbers as a piece: sizes and points as three numbers, in the order of [Kind]'s fields. None for
/// a count that does not fit the kind.
fn kind_of(kind: &str, n: &[f64]) -> Option<Kind> {
    let at = |i: usize| Vec3::new(n[i] as f32, n[i + 1] as f32, n[i + 2] as f32);
    Some(match (kind, n.len()) {
        ("box", 3) => Kind::Box { size: at(0) },
        ("conveyor", 6) => Kind::Conveyor {
            size: at(0),
            speed: n[3],
            yaw: n[4],
            pitch: n[5],
        },
        ("mover", 8) => Kind::Mover {
            size: at(0),
            to: at(3),
            period: n[6],
            phase: n[7],
        },
        ("turntable", 3) => Kind::Turntable {
            radius: n[0],
            speed: n[1],
            phase: n[2],
        },
        ("roller", 2) => Kind::Roller {
            speed: n[0],
            phase: n[1],
        },
        ("seesaw", 6) => Kind::Seesaw {
            size: at(0),
            amplitude: n[3],
            period: n[4],
            phase: n[5],
        },
        ("cylinder", 1) => Kind::Cylinder { radius: n[0] },
        ("ball", 1) => Kind::Ball { radius: n[0] },
        ("tiles", 7) => Kind::Tiles(Tiles {
            cols: n[0] as i64,
            rows: n[1] as i64,
            tile: n[2],
            gap: n[3],
            period: n[4],
            down: n[5],
            seed: n[6] as i64,
        }),
        ("other", 0) => Kind::Other,
        _ => return None,
    })
}

/// `[approach, tile, start delay, slack, margin seconds]`.
fn pace_of(speeds: &PackedFloat64Array) -> Option<Pace> {
    let &[approach, tile, start_delay, slack, margin_seconds] = speeds.as_slice() else {
        return None;
    };
    Some(Pace {
        approach,
        tile,
        start_delay,
        slack,
        margin_seconds,
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseDeck {
    pub(crate) deck: Deck,
    nodes: Nodes,
}

impl GSSimCourseDeck {
    pub(crate) fn tiles_warned(
        &self,
        before: f64,
        now: f64,
        ears: Vec3,
        earshot: f64,
    ) -> Vec<Vec3> {
        self.nodes
            .tiles_warned(&self.deck, before, now, ears, earshot)
    }
}

#[godot_api]
impl GSSimCourseDeck {
    /// Forgets every piece and what its tiles were last drawn as.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimCourseDeck.clear");
        self.deck.clear();
        self.nodes.clear();
    }

    #[func]
    pub(crate) fn set_tick_rate(&mut self, rate: i64) {
        crate::calls::hit("GSSimCourseDeck.set_tick_rate");
        self.deck.set_tick_rate(rate);
    }

    /// Adds the next piece of the course: every piece in order, so that the numbers agree. [param kind] is
    /// `box`, `conveyor`, `mover`, `turntable`, `roller`, `seesaw`, `cylinder`, `ball`, `tiles` or `other` (a
    /// piece that answers nothing); [param frame] is where it stands. False, adding an `other`, for a kind or
    /// a count of numbers that is not known.
    #[func]
    fn add(&mut self, kind: GString, frame: Transform3D, numbers: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimCourseDeck.add");
        let found = kind_of(&kind.to_string(), numbers.as_slice());
        self.deck.add(
            found.unwrap_or(Kind::Other),
            Xform {
                rows: frame.basis.rows.map(v3),
                origin: v3(frame.origin),
            },
        );
        found.is_some()
    }

    /// Keeps [param node] for [method pose]. [param kind] is `piece` (piece [param index] itself: no numbers), or a part
    /// of one: `spinner` (speed, phase), `pendulum` (swing, period, phase), `pusher` (x, y, z, yaw, reach, period,
    /// phase, duty) or `slats` (a belt's height, length and speed; the node's children run). False, keeping nothing,
    /// for a kind, a count of numbers or a piece that is not known.
    #[func]
    fn drive(
        &mut self,
        index: i64,
        node: Gd<Node3D>,
        kind: GString,
        numbers: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimCourseDeck.drive");
        self.nodes.add(
            &self.deck,
            index,
            node,
            &kind.to_string(),
            numbers.as_slice(),
        )
    }

    /// Keeps the tiles of the grid `index` under `node`: [method pose] drops them, and shakes them in `hazard` first.
    #[func]
    fn drive_tiles(
        &mut self,
        index: i64,
        node: Gd<Node3D>,
        hazard: Option<Gd<godot::classes::Material>>,
    ) -> bool {
        crate::calls::hit("GSSimCourseDeck.drive_tiles");
        self.nodes.add_tiles(&self.deck, index, node, hazard)
    }

    /// Puts every node [method drive] kept where it is at [param t] seconds, bodies in the physics server too.
    #[func]
    pub(crate) fn pose(&mut self, t: f64) {
        crate::calls::hit("GSSimCourseDeck.pose");
        self.nodes.pose(&mut self.deck, t);
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimCourseDeck.count");
        self.deck.count() as i64
    }

    /// Whether something solid is under [param point] on [param tick].
    #[func]
    fn supported(&self, point: Vector3, tick: i64) -> bool {
        crate::calls::hit("GSSimCourseDeck.supported");
        self.deck.supported(v3(point), tick)
    }

    /// Where a piece is at [param t] seconds.
    #[func]
    fn transform_at(&self, index: i64, t: f64) -> Transform3D {
        crate::calls::hit("GSSimCourseDeck.transform_at");
        let found = usize::try_from(index)
            .ok()
            .and_then(|i| self.deck.transform_at(i, t));
        found.map_or(Transform3D::IDENTITY, |x| {
            Transform3D::new(
                Basis {
                    rows: x.rows.map(vector),
                },
                vector(x.origin),
            )
        })
    }

    /// How far a piece moves a body standing at [param at] between [param tick] and the next.
    #[func]
    fn carry(&self, index: i64, at: Vector3, tick: i64) -> Vector3 {
        crate::calls::hit("GSSimCourseDeck.carry");
        usize::try_from(index).map_or(Vector3::ZERO, |i| vector(self.deck.carry(i, v3(at), tick)))
    }

    /// The tile under [param point] as piece, row and column; the piece is -1 where there is none.
    #[func]
    fn tile_cell(&self, point: Vector3) -> Vector3i {
        crate::calls::hit("GSSimCourseDeck.tile_cell");
        self.deck
            .tile_cell(v3(point))
            .map_or(Vector3i::new(-1, 0, 0), |c| {
                Vector3i::new(c.piece as i32, c.row as i32, c.col as i32)
            })
    }

    /// The offsets from [param point] to every column of the grid under it, nearest first.
    #[func]
    fn tile_columns(&self, point: Vector3) -> PackedVector3Array {
        crate::calls::hit("GSSimCourseDeck.tile_columns");
        self.deck
            .tile_columns(v3(point))
            .into_iter()
            .map(vector)
            .collect()
    }

    #[func]
    fn tile_shift(&self, piece: i64, point: Vector3, col: i64) -> Vector3 {
        crate::calls::hit("GSSimCourseDeck.tile_shift");
        usize::try_from(piece).map_or(Vector3::ZERO, |i| {
            vector(self.deck.tile_shift(i, v3(point), col))
        })
    }

    /// Whether every tile between two points stays up while a body crosses it. [param speeds]: approach, on
    /// tiles, start delay, slack, margin in seconds.
    #[func]
    fn crossing_clear(
        &self,
        from: Vector3,
        to: Vector3,
        tick: i64,
        line: Vector3,
        speeds: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimCourseDeck.crossing_clear");
        pace_of(&speeds).is_some_and(|pace| {
            self.deck
                .crossing_clear(v3(from), v3(to), tick, v3(line), &pace)
        })
    }

    /// Whether some moment of the cycle lets a body cross by column [param col]; speeds as `crossing_clear`.
    #[func]
    fn column_crossable(
        &self,
        piece: i64,
        col: i64,
        from: Vector3,
        to: Vector3,
        line: Vector3,
        speeds: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimCourseDeck.column_crossable");
        let (Ok(piece), Some(pace)) = (usize::try_from(piece), pace_of(&speeds)) else {
            return false;
        };
        self.deck
            .column_crossable(piece, col, v3(from), v3(to), v3(line), &pace)
    }

    #[func]
    fn tile_dropping(&self, piece: i64, sub: i64, tick: i64) -> bool {
        crate::calls::hit("GSSimCourseDeck.tile_dropping");
        usize::try_from(piece).is_ok_and(|i| self.deck.tile_dropping(i, sub, tick))
    }

    /// The tiles of a piece to draw again since the last call, three numbers each: index, 1 when down, and
    /// how near it is to dropping (0..1). The first call answers every tile.
    #[func]
    fn tiles_changed(&mut self, piece: i64, t: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimCourseDeck.tiles_changed");
        let Ok(piece) = usize::try_from(piece) else {
            return PackedFloat64Array::new();
        };
        self.deck
            .tiles_changed(piece, t)
            .into_iter()
            .flat_map(|c| [c.tile as f64, f64::from(u8::from(c.down)), c.warning])
            .collect()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseWalk {
    walk: Walk,
}

#[godot_api]
impl GSSimCourseWalk {
    #[func]
    fn set_path(&mut self, path: PackedVector3Array) {
        crate::calls::hit("GSSimCourseWalk.set_path");
        self.walk.set_path(list(&path));
    }

    /// Where each teleport starts (`Vector3.INF` for one that has no start yet) and ends.
    #[func]
    fn set_teleports(&mut self, from: PackedVector3Array, to: PackedVector3Array) -> bool {
        crate::calls::hit("GSSimCourseWalk.set_teleports");
        self.walk.set_teleports(&list(&from), &list(&to))
    }

    /// The bounds of the volumes that hurt: low corner and size.
    #[func]
    fn set_boxes(&mut self, at: PackedVector3Array, size: PackedVector3Array) -> bool {
        crate::calls::hit("GSSimCourseWalk.set_boxes");
        self.walk.set_boxes(&list(&at), &list(&size))
    }

    /// The first path point not yet reached, `Vector3.INF` past the last.
    #[func]
    fn next_point(&self, feet: Vector3) -> Vector3 {
        crate::calls::hit("GSSimCourseWalk.next_point");
        self.walk.next_point(v3(feet)).map_or(Vector3::INF, vector)
    }

    /// Whether the path passes a leg's end at [param to].
    #[func]
    fn path_uses(&self, to: Vector3) -> bool {
        crate::calls::hit("GSSimCourseWalk.path_uses");
        self.walk.path_uses(v3(to))
    }

    /// The first teleport starting beside [param feet] that ends at [param target], or -1.
    #[func]
    fn teleport_at(&self, target: Vector3, feet: Vector3) -> i64 {
        crate::calls::hit("GSSimCourseWalk.teleport_at");
        self.walk
            .teleport_at(v3(target), v3(feet))
            .map_or(-1, |i| i as i64)
    }

    /// The boxes [param probe] is over or under, less those starting over the head of a body at [param feet].
    #[func]
    fn hurt_at(&self, feet: Vector3, probe: Vector3) -> PackedInt32Array {
        crate::calls::hit("GSSimCourseWalk.hurt_at");
        self.walk.hurt_at(v3(feet), v3(probe)).into_iter().collect()
    }
}
