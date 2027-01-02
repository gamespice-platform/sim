//! `GSSimProcgen`: the work of GameSpice Procedural Generation's own steps, one call a step
//! (`gs_sim_procgen`). A step's settings are read from the step, the grid from the document, and every
//! number from the step's stream, which is left where the last draw put it.
//!
//! A step answers nothing when it worked, or `[message, detail]` when it refuses the map.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::random::unit_at;
use godot::builtin::AnyArray;
use godot::classes::hashing_context::HashType;
use godot::classes::{HashingContext, INode, Node, Time};
use godot::prelude::*;
use gs_sim_procgen::steps::{self, Corridors, Draw, Grid, Partition, Rect};
use gs_sim_procgen::{FLOOR, Limits, flood, is_walkable, seal, smooth, walkable};
use std::fmt::Write;

type Obj = Gd<Object>;

/// `GSProcGenMarkers.Placement`.
const ROOM_CENTRE: i64 = 0;
const FURTHEST_ROOM: i64 = 2;

fn side(length: i64) -> usize {
    usize::try_from(length).unwrap_or(0)
}

/// The `GSRandomStream` inside a `GSProcGenRandom`, read once and written back once.
struct Stream {
    core: Obj,
    key: u64,
    counter: i64,
}

impl Stream {
    fn open(random: &Obj) -> Self {
        let core = random.get("_s").to::<Obj>();
        Self {
            key: core.get("_key").to::<i64>() as u64,
            counter: core.get("_counter").to::<i64>(),
            core,
        }
    }

    fn close(mut self) {
        self.core.set("_counter", &self.counter.to_variant());
    }
}

impl Draw for Stream {
    fn unit(&mut self) -> f64 {
        let index = self.counter;
        self.counter = index.wrapping_add(1);
        unit_at(self.key, index)
    }
}

fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).to::<i64>()
}

fn float(of: &Obj, name: &str) -> f64 {
    of.get(name).to::<f64>()
}

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

fn grid(doc: &Obj) -> Grid {
    Grid {
        cells: doc.get("cells").to::<PackedByteArray>().to_vec(),
        width: int(doc, "width") as i32,
        height: int(doc, "height") as i32,
    }
}

fn keep(doc: &mut Obj, cells: Vec<u8>) {
    doc.set("cells", &PackedByteArray::from(cells).to_variant());
}

fn rooms_of(doc: &Obj) -> Vec<Rect> {
    let rooms = doc.get("rooms").to::<Array<Rect2i>>();
    rooms
        .iter_shared()
        .map(|r| Rect {
            x: r.position.x,
            y: r.position.y,
            w: r.size.x,
            h: r.size.y,
        })
        .collect()
}

fn markers_of(doc: &Obj) -> Array<VarDictionary> {
    doc.get("markers").to()
}

fn cell_of(marker: &VarDictionary) -> Vector2i {
    marker
        .get("cell")
        .and_then(|cell| cell.try_to().ok())
        .unwrap_or(Vector2i::ZERO)
}

fn kind_of(marker: &VarDictionary) -> String {
    marker
        .get("kind")
        .map(|kind| kind.stringify().to_string())
        .unwrap_or_default()
}

fn mark(doc: &Obj, kind: &str, (x, y): steps::Cell, room: Option<usize>) {
    let mut marker = vdict! { "kind" => kind, "cell" => Vector2i::new(x, y) };
    if let Some(room) = room {
        marker.set("room", room as i64);
    }
    markers_of(doc).push(&marker);
}

fn done() -> PackedStringArray {
    PackedStringArray::new()
}

fn refuse(message: String, detail: String) -> PackedStringArray {
    [GString::from(&message), GString::from(&detail)]
        .into_iter()
        .collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimProcgen {}

#[godot_api]
impl GSSimProcgen {
    /// `GSProcGenCave`: noise, then the smoothing passes.
    #[func]
    fn cave(step: Obj, mut doc: Obj, stream: Obj) -> PackedStringArray {
        crate::calls::hit("GSSimProcgen.cave");
        let mut draw = Stream::open(&stream);
        let mut map = grid(&doc);
        let fill = float(&step, "fill_chance");
        let limits = Limits {
            birth: int(&step, "birth_limit"),
            death: int(&step, "death_limit"),
            solid_border: flag(&step, "solid_border"),
        };
        steps::noise(&mut map, &mut draw, fill, limits.solid_border);
        draw.close();
        let cells = smooth(
            &map.cells,
            side(i64::from(map.width)),
            side(i64::from(map.height)),
            side(int(&step, "iterations")),
            limits,
        );
        let open = cells.iter().filter(|c| **c == FLOOR).count();
        keep(&mut doc, cells);
        if open < 8 {
            return refuse(
                "the cave came out almost solid".into(),
                format!(
                    "fill_chance {fill:.2} with birth_limit {} closes everything",
                    limits.birth
                ),
            );
        }
        done()
    }

    /// `GSProcGenRooms`: a room in every leaf of a binary space partition.
    #[func]
    fn rooms(step: Obj, mut doc: Obj, stream: Obj) -> PackedStringArray {
        crate::calls::hit("GSSimProcgen.rooms");
        let mut draw = Stream::open(&stream);
        let mut map = grid(&doc);
        map.cells.fill(int(&step, "wall_value") as u8);
        let rule = Partition {
            min_leaf: int(&step, "min_leaf") as i32,
            jitter: float(&step, "split_jitter"),
            margin: float(&step, "margin"),
        };
        let found = steps::rooms(map.width, map.height, &mut draw, rule);
        draw.close();
        let floor = int(&step, "floor_value") as u8;
        let mut rooms = doc.get("rooms").to::<Array<Rect2i>>();
        rooms.clear();
        doc.get("links").to::<Array<Vector2i>>().clear();
        for room in &found {
            map.fill(*room, floor);
            rooms.push(Rect2i::from_components(room.x, room.y, room.w, room.h));
        }
        keep(&mut doc, map.cells);
        let wanted = int(&step, "min_rooms");
        if (found.len() as i64) < wanted {
            return refuse(
                format!("only {} rooms fitted, {wanted} wanted", found.len()),
                "the map is too small for this leaf size, or the seed was unlucky".into(),
            );
        }
        done()
    }

    /// `GSProcGenConnect`: a spanning tree of corridors, then the extra loops. One room is already joined.
    #[func]
    fn connect_rooms(step: Obj, mut doc: Obj, stream: Obj) {
        crate::calls::hit("GSSimProcgen.connect_rooms");
        let centres: Vec<_> = rooms_of(&doc).into_iter().map(Rect::centre).collect();
        if centres.len() < 2 {
            return;
        }
        let mut kept = doc.get("links").to::<Array<Vector2i>>();
        let mut links: Vec<_> = kept.iter_shared().map(|l| (l.x, l.y)).collect();
        let before = links.len();
        let mut map = grid(&doc);
        let mut draw = Stream::open(&stream);
        let rule = Corridors {
            extra_loops: int(&step, "extra_loops"),
            width: int(&step, "corridor_width") as i32,
            elbow: flag(&step, "elbow"),
            floor: int(&step, "floor_value") as u8,
        };
        steps::connect(&mut map, &centres, &mut links, &mut draw, rule);
        draw.close();
        for (a, b) in &links[before..] {
            kept.push(Vector2i::new(*a, *b));
        }
        keep(&mut doc, map.cells);
    }

    /// `GSProcGenMarkers`: a marker per room, in the furthest room, or spread over the floor.
    #[func]
    fn markers(step: Obj, doc: Obj, stream: Obj) -> PackedStringArray {
        crate::calls::hit("GSSimProcgen.markers");
        let kind = step.get("kind").stringify().to_string();
        let count = int(&step, "count");
        match int(&step, "placement") {
            ROOM_CENTRE => {
                let rooms = rooms_of(&doc);
                let mut draw = Stream::open(&stream);
                let order = steps::shuffled(rooms.len(), &mut draw);
                draw.close();
                let wanted = if count > 0 { side(count) } else { rooms.len() };
                for room in order.into_iter().take(wanted) {
                    mark(&doc, &kind, rooms[room].centre(), Some(room));
                }
            }
            FURTHEST_ROOM => {
                let rooms = rooms_of(&doc);
                if let Some(room) = steps::furthest(&rooms) {
                    mark(&doc, &kind, rooms[room].centre(), Some(room));
                }
            }
            _ => {
                let taken = markers_of(&doc)
                    .iter_shared()
                    .map(|m| cell_of(&m))
                    .map(|c| (c.x, c.y))
                    .collect();
                let apart = int(&step, "min_separation");
                let mut draw = Stream::open(&stream);
                let tries = int(&step, "attempts_each");
                let placed = steps::scatter(&grid(&doc), &mut draw, taken, count, tries, apart);
                draw.close();
                for cell in &placed {
                    mark(&doc, &kind, *cell, None);
                }
                if (placed.len() as i64) < count {
                    return refuse(
                        format!("only placed {} of {count} '{kind}'", placed.len()),
                        format!("not enough walkable space at a separation of {apart}"),
                    );
                }
            }
        }
        done()
    }

    /// `GSProcGenValidate`: floods from the start, refuses a map that cannot be finished, and seals what
    /// the flood missed.
    #[func]
    fn validate(step: Obj, mut doc: Obj) -> PackedStringArray {
        crate::calls::hit("GSSimProcgen.validate");
        let from = step.get("from_kind").stringify().to_string();
        let markers: Vec<_> = markers_of(&doc)
            .iter_shared()
            .map(|m| (kind_of(&m), cell_of(&m)))
            .collect();
        let Some((_, start)) = markers.iter().find(|(kind, _)| *kind == from) else {
            return refuse(
                format!("nothing to flood from: no '{from}' marker"),
                "a validate step placed after nothing that places a start has nothing to check"
                    .into(),
            );
        };
        let map = grid(&doc);
        if !is_walkable(map.at(start.x, start.y)) {
            return refuse(
                format!("the '{from}' marker is inside a wall"),
                format!("at {},{}", start.x, start.y),
            );
        }
        let reached = flood(
            &map.cells,
            side(i64::from(map.width)),
            side(i64::from(map.height)),
            i64::from(start.x),
            i64::from(start.y),
        );
        let open = walkable(&map.cells);
        let fraction = reached.len() as f64 / open.max(1) as f64;
        if fraction < float(&step, "min_connected_fraction") {
            return refuse(
                format!(
                    "only {:.0}% of the walkable space is reachable",
                    fraction * 100.0
                ),
                "a map that is connected and mostly wasted reads as a generator making small maps"
                    .into(),
            );
        }
        let mut met = vec![false; map.cells.len()];
        for at in &reached {
            met[*at as usize] = true;
        }
        let must: Vec<String> = step
            .get("must_reach")
            .to::<Array<StringName>>()
            .iter_shared()
            .map(|kind| kind.to_string())
            .collect();
        for (kind, cell) in &markers {
            if !must.is_empty() && !must.contains(kind) {
                continue;
            }
            let at = i64::from(cell.y) * i64::from(map.width) + i64::from(cell.x);
            let found = usize::try_from(at).ok().and_then(|at| met.get(at));
            if found != Some(&true) {
                return refuse(
                    format!(
                        "'{kind}' at {},{} cannot be reached from the start",
                        cell.x, cell.y
                    ),
                    String::new(),
                );
            }
        }
        let mut meta = doc.get("meta").to::<VarDictionary>();
        let missed = open - reached.len();
        if missed > 0 && flag(&step, "fill_unreachable") {
            keep(&mut doc, seal(&map.cells, &reached));
            meta.set("unreachable_filled", missed as i64);
        }
        meta.set("reachable_cells", reached.len() as i64);
        done()
    }

    /// The walkable cells reachable four ways from ([param x], [param y]), in the order they are met.
    #[func]
    fn flood(cells: PackedByteArray, width: i64, height: i64, x: i64, y: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimProcgen.flood");
        PackedInt32Array::from(flood(cells.as_slice(), side(width), side(height), x, y))
    }

    /// Sets every cell of [param doc] inside [param area].
    #[func]
    fn fill_rect(mut doc: Obj, area: Rect2i, value: i64) {
        crate::calls::hit("GSSimProcgen.fill_rect");
        let mut map = grid(&doc);
        let (at, size) = (area.position, area.size);
        let rect = Rect {
            x: at.x,
            y: at.y,
            w: size.x,
            h: size.y,
        };
        map.fill(rect, value as u8);
        keep(&mut doc, map.cells);
    }

    /// SHA-256 of the size, the cells, the rooms, the links and the markers, each in its own order.
    #[func]
    fn fingerprint(doc: Obj) -> GString {
        crate::calls::hit("GSSimProcgen.fingerprint");
        let mut bytes = format!("{}:{}|", int(&doc, "width"), int(&doc, "height")).into_bytes();
        bytes.extend_from_slice(doc.get("cells").to::<PackedByteArray>().as_slice());
        let mut parts: Vec<String> = rooms_of(&doc)
            .into_iter()
            .map(|r| format!("r{},{},{},{}", r.x, r.y, r.w, r.h))
            .collect();
        let links = doc.get("links").to::<Array<Vector2i>>();
        parts.extend(links.iter_shared().map(|l| format!("l{},{}", l.x, l.y)));
        parts.extend(markers_of(&doc).iter_shared().map(|m| {
            let cell = cell_of(&m);
            format!("m{},{},{}", kind_of(&m), cell.x, cell.y)
        }));
        bytes.extend_from_slice(parts.join("|").as_bytes());
        let mut hash = HashingContext::new_gd();
        hash.start(HashType::SHA256);
        hash.update(&PackedByteArray::from(bytes));
        let mut hex = String::with_capacity(64);
        for byte in hash.finish().as_slice() {
            // Writing to a String cannot fail.
            let _ = write!(hex, "{byte:02x}");
        }
        GString::from(&hex)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimProcgenRunnerNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimProcgenRunnerNode {
    fn process(&mut self, _delta: f64) {
        let mut runner = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if !runner.get("_running").booleanize() {
            return;
        }
        let start = Time::singleton().get_ticks_msec() as i64;
        runner.set("_started_ms", &start.to_variant());
        let Ok(pipeline) = runner.get("pipeline").try_to::<Gd<Object>>() else {
            return;
        };
        let Ok(mut root) = runner.get("_root").try_to::<Gd<Object>>() else {
            return;
        };
        let Ok(mut doc) = runner.get("_doc").try_to::<Gd<Object>>() else {
            return;
        };
        let steps = pipeline.get("steps").to::<AnyArray>();
        let mut index = runner.get("_index").to::<i64>();
        while index < steps.len() as i64 {
            let step = steps.at(index as usize);
            index += 1;
            runner.set("_index", &index.to_variant());
            let Ok(mut step) = step.try_to::<Gd<Object>>() else {
                continue;
            };
            if !step.get("enabled").booleanize() {
                continue;
            }
            let name = step.get("step_name");
            runner.emit_signal("step_started", vslice![name, index, steps.len() as i64]);
            let stream = root.call("stream", std::slice::from_ref(&name));
            let Ok(mut result) = step
                .call("apply", vslice![doc, stream])
                .try_to::<Gd<Object>>()
            else {
                return;
            };
            if !result.get("ok").booleanize() {
                let failure = result.call(
                    "wrap",
                    &[format!("step '{}'", name.stringify()).to_variant()],
                );
                runner.call("_on_attempt_failed", &[failure]);
                return;
            }
            if Time::singleton().get_ticks_msec() as i64 - start
                >= runner.get("frame_budget_ms").to::<i64>()
            {
                return;
            }
        }
        runner.set("_running", &false.to_variant());
        runner.set_process(false);
        let fingerprint = doc.call("fingerprint", &[]);
        doc.get("meta")
            .call("set", vslice!["fingerprint", fingerprint]);
        let Ok(mut result) = runner.get("_result_type").try_to::<Gd<Object>>() else {
            return;
        };
        let value = result.call("success", vslice![doc]);
        runner.emit_signal("finished", vslice![doc, value]);
    }
}
